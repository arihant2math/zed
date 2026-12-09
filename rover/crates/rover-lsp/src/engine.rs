//! The engine behind the server: the services of `rover-core`, `rover-ide` and `rover-toml`
//! answering the requests.

pub mod actions;
pub mod analysis;
pub mod completion;
pub mod diagnostics;
pub mod diff;
pub mod hover;
pub mod macros;
pub mod navigation;
pub mod presentation;
pub mod project;

use std::panic::{self, AssertUnwindSafe};
use std::sync::Arc;

use camino::Utf8PathBuf;
use lsp_types as lsp;
use parking_lot::RwLock;
use rover_base::cancel::Cancelled;
use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_base::vfs::VfsPath;
use rover_db::edit::WorkspaceEdit;
use rover_db::events::FilesChanged;
use rover_db::macro_overlay::MacroExpansionOverlay;
use rover_db::{DbSnapshot, RoverDb};
use rover_ide::framework::{
    Annotation, CodeVisionEntry, FilePosition, FileRange, FoldingDescriptor, HighlightRange,
    InlayHint, NavigationTarget, ParameterInfo, StructureViewElement, UsageInfo,
};
use rover_syntax::text_edit::TextEdit;
use serde::Deserialize;
use serde_json::Value;

use crate::engine::diagnostics::Passes;
use crate::engine::project::{ProjectEvent, ProjectModel};
use crate::handlers::{EngineHooks, HoverResult};
use crate::protocol::{ExpandedMacro, ExternalDocsUrls, Health, MacroExpansion, Runnable};
use crate::sandbox::Sandbox;
use crate::server::Notifier;

/// The options the client passes in `initializationOptions`, the `lsp.rover` settings of
/// Zed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct InitializationOptions {
    /// The directory of the `cargo` and `rustc` binaries to use.
    pub toolchain_path: Option<Utf8PathBuf>,
    /// The sources of the standard library, if they are not found through the toolchain.
    pub explicit_path_to_stdlib: Option<String>,
    /// Manifests of Cargo projects to load in addition to the ones of the workspace folders.
    pub linked_projects: Vec<Utf8PathBuf>,
    pub inlay_hints: InlayHintsOptions,
    pub code_vision: CodeVisionOptions,
    pub rustfmt: RustfmtOptions,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct InlayHintsOptions {
    pub type_hints: bool,
    pub parameter_hints: bool,
    pub chaining_hints: bool,
    /// Hints marking the end of exclusive ranges, `..` shown as `..<`.
    pub range_exclusive_hints: bool,
}

impl Default for InlayHintsOptions {
    fn default() -> InlayHintsOptions {
        InlayHintsOptions {
            type_hints: true,
            parameter_hints: true,
            chaining_hints: true,
            range_exclusive_hints: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CodeVisionOptions {
    pub implementations: bool,
    pub references: bool,
    /// Usages of elements whose search may be slow: fields, variants, associated items.
    pub references_slow: bool,
}

impl Default for CodeVisionOptions {
    fn default() -> CodeVisionOptions {
        CodeVisionOptions {
            implementations: true,
            references: true,
            references_slow: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RustfmtOptions {
    /// Formats whole files with rustfmt instead of the formatter of the engine.
    pub use_rustfmt: bool,
    pub additional_arguments: String,
}

impl Default for RustfmtOptions {
    fn default() -> RustfmtOptions {
        RustfmtOptions {
            use_rustfmt: true,
            additional_arguments: String::new(),
        }
    }
}

/// The engine of `rover-core`, `rover-ide` and `rover-toml`.
#[derive(Debug, Default)]
pub struct RoverEngine {
    options: RwLock<InitializationOptions>,
}

impl RoverEngine {
    pub fn new() -> RoverEngine {
        RoverEngine::default()
    }

    fn options(&self) -> InitializationOptions {
        self.options.read().clone()
    }
}

/// Runs `f`, logging a panic instead of propagating it so that one failing engine part does
/// not take a whole request down. Cancellation keeps unwinding.
pub(crate) fn guarded<T>(name: &str, f: impl FnOnce() -> T) -> Option<T> {
    match panic::catch_unwind(AssertUnwindSafe(f)) {
        Ok(value) => Some(value),
        Err(payload) if Cancelled::is_cancelled_payload(payload.as_ref()) => {
            panic::resume_unwind(payload)
        }
        Err(payload) => {
            let message = payload
                .downcast_ref::<&str>()
                .copied()
                .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
                .unwrap_or("unknown panic");
            tracing::warn!("`{name}` failed: {message}");
            None
        }
    }
}

impl EngineHooks for RoverEngine {
    fn initialized(
        &self,
        db: &Arc<RoverDb>,
        workspace_roots: &[VfsPath],
        initialization_options: Option<&Value>,
        notifier: &Notifier,
    ) {
        let options: InitializationOptions = initialization_options
            .and_then(|options| {
                serde_json::from_value(options.clone())
                    .inspect_err(|error| tracing::warn!("invalid initialization options: {error}"))
                    .ok()
            })
            .unwrap_or_default();
        let model = ProjectModel::install(db);
        if let Some(path) = &options.toolchain_path {
            model.set_toolchain_home(path);
        }
        if let Some(path) = &options.explicit_path_to_stdlib {
            model
                .settings()
                .modify(|settings| settings.explicit_path_to_stdlib = Some(path.clone()));
        }
        *self.options.write() = options.clone();
        let reporter = notifier.clone();
        model.set_event_sink(Arc::new(move |event| report(&reporter, event)));
        refresh_on_macro_expansions(db, notifier.clone());
        model.load(workspace_roots, &options.linked_projects);
    }

    fn workspace_folders_changed(&self, db: &Arc<RoverDb>, workspace_roots: &[VfsPath]) {
        ProjectModel::install(db).update_roots(workspace_roots);
    }

    fn diagnostics(&self, db: &DbSnapshot<'_>, file_id: FileId) -> Vec<Annotation> {
        diagnostics::annotations(db, file_id, Passes::ALL, None)
    }

    fn completion(
        &self,
        db: &DbSnapshot<'_>,
        position: FilePosition,
        context: Option<&lsp::CompletionContext>,
    ) -> Option<lsp::CompletionResponse> {
        completion::completion(db, position, context)
    }

    fn resolve_completion(
        &self,
        sandbox: &Sandbox,
        item: lsp::CompletionItem,
        snippets: bool,
    ) -> lsp::CompletionItem {
        completion::resolve(sandbox, item, snippets)
    }

    fn hover(&self, db: &DbSnapshot<'_>, position: FilePosition) -> Option<HoverResult> {
        hover::hover(db, position)
    }

    fn signature_help(&self, db: &DbSnapshot<'_>, position: FilePosition) -> Option<ParameterInfo> {
        presentation::signature_help(db, position.file_id, position.offset)
    }

    fn goto_definition(
        &self,
        db: &DbSnapshot<'_>,
        position: FilePosition,
    ) -> Vec<NavigationTarget> {
        navigation::definition(db, position)
    }

    fn goto_declaration(
        &self,
        db: &DbSnapshot<'_>,
        position: FilePosition,
    ) -> Vec<NavigationTarget> {
        navigation::declaration(db, position)
    }

    fn goto_type_definition(
        &self,
        db: &DbSnapshot<'_>,
        position: FilePosition,
    ) -> Vec<NavigationTarget> {
        navigation::type_definition(db, position)
    }

    fn goto_implementation(
        &self,
        db: &DbSnapshot<'_>,
        position: FilePosition,
    ) -> Vec<NavigationTarget> {
        navigation::implementation(db, position)
    }

    fn find_usages(
        &self,
        db: &DbSnapshot<'_>,
        position: FilePosition,
        include_declaration: bool,
    ) -> Vec<UsageInfo> {
        navigation::usages(db, position, include_declaration, None)
    }

    fn highlight_usages(&self, db: &DbSnapshot<'_>, position: FilePosition) -> Vec<UsageInfo> {
        navigation::highlights(db, position)
    }

    fn structure_view(&self, db: &DbSnapshot<'_>, file_id: FileId) -> Vec<StructureViewElement> {
        presentation::structure(db, file_id)
    }

    fn workspace_symbols(&self, db: &DbSnapshot<'_>, query: &str) -> Vec<NavigationTarget> {
        navigation::workspace_symbols(db, query)
    }

    fn code_vision(&self, db: &DbSnapshot<'_>, file_id: FileId) -> Vec<CodeVisionEntry> {
        presentation::code_vision(db, file_id, self.options().code_vision)
    }

    fn folding(&self, db: &DbSnapshot<'_>, file_id: FileId) -> Vec<FoldingDescriptor> {
        presentation::folding(db, file_id)
    }

    fn selection_ranges(&self, db: &DbSnapshot<'_>, position: FilePosition) -> Vec<TextRange> {
        presentation::selection_ranges(db, position.file_id, position.offset)
    }

    fn highlighting(
        &self,
        db: &DbSnapshot<'_>,
        file_id: FileId,
        range: Option<TextRange>,
    ) -> Vec<HighlightRange> {
        presentation::highlighting(db, file_id, range)
    }

    fn inlay_hints(&self, db: &DbSnapshot<'_>, range: FileRange) -> Vec<InlayHint> {
        presentation::inlay_hints(db, range, self.options().inlay_hints)
    }

    fn parent_module(&self, db: &DbSnapshot<'_>, position: FilePosition) -> Vec<NavigationTarget> {
        navigation::parent_module(db, position)
    }

    fn external_docs(
        &self,
        db: &DbSnapshot<'_>,
        position: FilePosition,
    ) -> Option<ExternalDocsUrls> {
        hover::external_docs(db, position)
    }

    fn runnables(
        &self,
        db: &DbSnapshot<'_>,
        file_id: FileId,
        offset: Option<TextSize>,
    ) -> Vec<Runnable> {
        presentation::runnables(db, file_id, offset)
    }

    fn expand_macro(&self, db: &DbSnapshot<'_>, position: FilePosition) -> Option<ExpandedMacro> {
        macros::expand_recursively(db, position)
    }

    fn rover_expand_macro(
        &self,
        db: &DbSnapshot<'_>,
        position: FilePosition,
        recursive: bool,
        _step: Option<u32>,
    ) -> Option<MacroExpansion> {
        macros::expand(db, position, recursive)
    }

    fn goto_super(&self, db: &DbSnapshot<'_>, position: FilePosition) -> Vec<NavigationTarget> {
        navigation::goto_super(db, position)
    }

    fn code_actions(
        &self,
        db: &DbSnapshot<'_>,
        range: FileRange,
        context: &lsp::CodeActionContext,
    ) -> Vec<lsp::CodeActionOrCommand> {
        actions::code_actions(db, range, context)
    }

    fn resolve_code_action(&self, sandbox: &Sandbox, action: lsp::CodeAction) -> lsp::CodeAction {
        actions::resolve_code_action(sandbox, action)
    }

    fn format(
        &self,
        db: &DbSnapshot<'_>,
        file_id: FileId,
        range: Option<TextRange>,
    ) -> Option<TextEdit> {
        actions::format(db, file_id, range, &self.options().rustfmt)
    }

    fn prepare_rename(
        &self,
        db: &DbSnapshot<'_>,
        position: FilePosition,
    ) -> Result<Option<TextRange>, String> {
        actions::prepare_rename(db, position)
    }

    fn rename(
        &self,
        db: &DbSnapshot<'_>,
        position: FilePosition,
        new_name: &str,
    ) -> Result<WorkspaceEdit, String> {
        actions::rename(db, position, new_name)
    }

    fn refresh_cargo(&self, db: &Arc<RoverDb>, manifest_path: Option<&str>) -> bool {
        ProjectModel::install(db).refresh(manifest_path.map(camino::Utf8Path::new))
    }
}

/// Macros are expanded in the background; the analysis results change once their expansions
/// are written to the database.
fn refresh_on_macro_expansions(db: &Arc<RoverDb>, notifier: Notifier) {
    let weak = Arc::downgrade(db);
    db.events().subscribe::<FilesChanged>(move |event| {
        let Some(db) = weak.upgrade() else {
            return;
        };
        let expanded = event
            .changed
            .iter()
            .chain(&event.deleted)
            .filter_map(|&file_id| db.file_path(file_id))
            .any(|path| MacroExpansionOverlay::is_expansion_path(&path));
        if expanded {
            notifier.refresh();
        }
    });
}

fn report(notifier: &Notifier, event: ProjectEvent) {
    match event {
        ProjectEvent::Loading => {
            notifier.status(Health::Ok, false, Some("Loading Cargo projects".to_owned()));
        }
        ProjectEvent::Loaded { projects, files } => {
            notifier.status(
                Health::Ok,
                true,
                Some(format!("Loaded {projects} Cargo project(s), {files} files")),
            );
            notifier.refresh();
        }
        ProjectEvent::Failed { message } => {
            notifier.status(Health::Warning, true, Some(message.clone()));
            notifier.show_message(lsp::MessageType::WARNING, message);
        }
        ProjectEvent::Message { message } => {
            notifier.show_message(lsp::MessageType::INFO, message);
        }
    }
}
