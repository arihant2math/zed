//! The engine behind the server: the services of `rover-core`, `rover-ide` and `rover-toml`
//! answering the requests.

pub mod actions;
pub mod analysis;
pub mod cargo;
pub mod completion;
pub mod console;
pub mod creation;
pub mod diagnostics;
pub mod diff;
pub mod editing;
pub mod flycheck;
pub mod hierarchy;
pub mod hover;
pub mod join_lines;
pub mod macros;
pub mod navigation;
pub mod nextest;
pub mod presentation;
pub mod project;
pub mod refactoring;

use std::panic::{self, AssertUnwindSafe};
use std::sync::Arc;

use lsp_types as lsp;
use parking_lot::RwLock;
use rover_base::cancel::{CancellationToken, Cancelled};
use rover_base::experiments::Experiments;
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
use rover_ide::runconfig::nextest::TestRunner;
use rover_ide::ssr::RsPredefinedConfigurations;
use rover_syntax::text_edit::TextEdit;
use rustc_hash::FxHashMap;
use serde_json::Value;

pub use crate::config::{
    CodeVisionOptions, ExternalLinterOptions, InitializationOptions, InlayHintsOptions,
    RustfmtOptions,
};
use crate::engine::diagnostics::Passes;
use crate::engine::project::{ProjectEvent, ProjectModel};
use crate::handlers::console::{ConsoleLaunch, ConsoleLaunchError};
use crate::handlers::{
    CallHierarchyCall, CargoLens, EngineHooks, ExpressionTypeEntry, HoverResult, PlaygroundCode,
    RefactoringRun, RefactoringRunOutcome, SourceChange,
};
use crate::protocol::{
    Banner, CargoAttachCandidate, CargoProfileInfo, CargoProjectsChanged,
    CargoProjectsChangedParams, CargoRunTargetParams, CargoWorkspaceResult, ConsoleVariable,
    CreateCrateResult, DebugTarget, ExpandedMacro, ExternalDocsUrls, FeatureState, Health,
    InstallCargoGenerateResult, MacroExpansion, MoveDirection, NewProjectParams,
    NewProjectTemplatesResult, NewProjectValidateResult, NextestDebugTargetsParams,
    NextestRerunFailedParams, PasteKind, PasteMode, Runnable, SsrTemplate, Surrounder,
    ToggleCargoFeatureArgs,
};
use crate::sandbox::Sandbox;
use crate::server::Notifier;

/// The engine of `rover-core`, `rover-ide` and `rover-toml`.
#[derive(Debug, Default)]
pub struct RoverEngine {
    options: RwLock<InitializationOptions>,
    consoles: console::Consoles,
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
        let options = InitializationOptions::parse(initialization_options);
        let model = ProjectModel::install(db);
        if let Some(path) = &options.toolchain_path {
            model.set_toolchain_home(path);
        }
        if let Some(path) = &options.explicit_path_to_stdlib {
            model
                .settings()
                .modify(|settings| settings.explicit_path_to_stdlib = Some(path.clone()));
        }
        model.configure_cargo(&options.cargo);
        for (feature_id, enabled) in options.experimental_features() {
            Experiments::set_feature_enabled(feature_id, enabled);
        }
        *self.options.write() = options.clone();
        flycheck::configure(db, &options.external_linter);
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

    fn edited_diagnostics(
        &self,
        db: &DbSnapshot<'_>,
        file_id: FileId,
        edited: &[TextRange],
    ) -> Option<(Vec<TextRange>, Vec<Annotation>)> {
        diagnostics::edited_item_annotations(db, file_id, edited)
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

    fn call_hierarchy_targets(
        &self,
        db: &DbSnapshot<'_>,
        position: FilePosition,
    ) -> Vec<NavigationTarget> {
        hierarchy::targets(db, position)
    }

    fn incoming_calls(
        &self,
        db: &DbSnapshot<'_>,
        position: FilePosition,
    ) -> Vec<CallHierarchyCall> {
        hierarchy::incoming(db, position)
    }

    fn outgoing_calls(
        &self,
        db: &DbSnapshot<'_>,
        position: FilePosition,
    ) -> Vec<CallHierarchyCall> {
        hierarchy::outgoing(db, position)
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
        test_runner: Option<TestRunner>,
        profile: Option<&str>,
    ) -> Vec<Runnable> {
        let options = self.options();
        let test_runner = test_runner.unwrap_or(options.test_runner);
        let profile = profile.map(str::to_owned).or(options.runnables.profile);
        presentation::runnables(db, file_id, offset, profile.as_deref())
            .into_iter()
            .map(|runnable| nextest::with_test_runner(runnable, test_runner))
            .collect()
    }

    fn cargo_profiles(&self, db: &DbSnapshot<'_>, manifest_path: &str) -> Vec<CargoProfileInfo> {
        cargo::profiles(db, manifest_path)
    }

    fn nextest_rerun_failed(&self, params: &NextestRerunFailedParams) -> Option<Runnable> {
        nextest::rerun_failed(params)
    }

    fn nextest_debug_targets(
        &self,
        db: &Arc<RoverDb>,
        params: &NextestDebugTargetsParams,
    ) -> Result<Vec<DebugTarget>, String> {
        nextest::debug_targets(db, params)
    }

    fn expand_macro(&self, db: &DbSnapshot<'_>, position: FilePosition) -> Option<ExpandedMacro> {
        macros::expand_recursively(db, position)
    }

    fn rover_expand_macro(
        &self,
        db: &DbSnapshot<'_>,
        position: FilePosition,
        recursive: bool,
        step: Option<u32>,
    ) -> Option<MacroExpansion> {
        macros::expand(db, position, recursive, step)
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
        actions::code_actions(db, range, context, &self.options())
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

    fn flycheck(
        &self,
        db: &Arc<RoverDb>,
        file_id: Option<FileId>,
        options: &ExternalLinterOptions,
        cancel: &CancellationToken,
    ) -> Option<FxHashMap<lsp::Url, Vec<lsp::Diagnostic>>> {
        flycheck::run(db, file_id, options, cancel)
    }

    fn configure_linter(&self, db: &Arc<RoverDb>, options: &ExternalLinterOptions) {
        self.options.write().external_linter = options.clone();
        flycheck::configure(db, options);
    }

    fn did_open(&self, db: &Arc<RoverDb>, file_id: FileId) {
        if let (Some(model), Some(path)) = (db.try_service::<ProjectModel>(), db.file_path(file_id))
        {
            model.file_opened(&path);
        }
    }

    fn did_save(&self, db: &Arc<RoverDb>, file_id: FileId) {
        if let (Some(model), Some(path)) = (db.try_service::<ProjectModel>(), db.file_path(file_id))
        {
            model.file_saved(&path);
        }
    }

    fn new_project_templates(&self, db: &Arc<RoverDb>) -> NewProjectTemplatesResult {
        creation::templates(db)
    }

    fn validate_new_project(&self, params: &NewProjectParams) -> NewProjectValidateResult {
        creation::validate(params)
    }

    fn create_new_project(&self, params: &NewProjectParams) -> Result<String, String> {
        creation::create(params)
    }

    fn install_cargo_generate(&self, toolchain_path: Option<&str>) -> InstallCargoGenerateResult {
        creation::install_cargo_generate(toolchain_path)
    }

    fn create_crate(
        &self,
        db: &Arc<RoverDb>,
        parent: &VfsPath,
        name: &str,
        binary: bool,
    ) -> CreateCrateResult {
        creation::create_crate(db, parent, name, binary)
    }

    fn attach_module(
        &self,
        sandbox: &Sandbox,
        directory: &VfsPath,
        name: &str,
    ) -> Result<WorkspaceEdit, String> {
        creation::attach_module(sandbox.db(), directory, name)
    }

    fn join_lines(
        &self,
        sandbox: &Sandbox,
        file_id: FileId,
        ranges: &[TextRange],
    ) -> Option<SourceChange> {
        editing::join_lines(sandbox, file_id, ranges)
    }

    fn move_statement(
        &self,
        sandbox: &Sandbox,
        selection: FileRange,
        direction: MoveDirection,
    ) -> Option<SourceChange> {
        editing::move_statement(sandbox, selection, direction)
    }

    fn surrounders(&self, db: &DbSnapshot<'_>, selection: FileRange) -> Vec<Surrounder> {
        editing::surrounders(db, selection)
    }

    fn surround_with(
        &self,
        sandbox: &Sandbox,
        selection: FileRange,
        surrounder_id: &str,
    ) -> Option<SourceChange> {
        editing::surround_with(sandbox, selection, surrounder_id)
    }

    fn smart_enter(&self, sandbox: &Sandbox, position: FilePosition) -> Option<SourceChange> {
        editing::smart_enter(sandbox, position)
    }

    fn paste_transform(
        &self,
        sandbox: &Sandbox,
        range: FileRange,
        pasted_text: &str,
        mode: PasteMode,
    ) -> Option<(SourceChange, PasteKind)> {
        editing::paste_transform(sandbox, range, pasted_text, mode)
    }

    fn expression_types(
        &self,
        db: &DbSnapshot<'_>,
        position: FilePosition,
        selection: Option<TextRange>,
    ) -> Vec<ExpressionTypeEntry> {
        editing::expression_types(db, position, selection)
    }

    fn linked_editing_ranges(&self, db: &DbSnapshot<'_>, position: FilePosition) -> Vec<TextRange> {
        editing::linked_editing_ranges(db, position)
    }

    fn playground_code(&self, db: &DbSnapshot<'_>, selection: FileRange) -> Option<PlaygroundCode> {
        editing::playground_code(db, selection)
    }

    fn share_in_playground(
        &self,
        db: &Arc<RoverDb>,
        selection: FileRange,
    ) -> Result<String, String> {
        let snapshot = db.snapshot();
        snapshot
            .run(|db| editing::share_in_playground(db, selection))
            .unwrap_or_else(|_| Err("The document changed".to_owned()))
    }

    fn ssr_templates(&self, _db: &DbSnapshot<'_>) -> Vec<SsrTemplate> {
        RsPredefinedConfigurations::create_predefined_templates()
            .into_iter()
            .map(|configuration| SsrTemplate {
                id: configuration.ref_name,
                name: configuration.name,
                search_pattern: configuration.pattern,
                replace_pattern: None,
            })
            .collect()
    }

    fn console_opened(&self, db: &Arc<RoverDb>, session_id: &str) {
        self.consoles.open(db, session_id);
    }

    fn console_executed(
        &self,
        db: &Arc<RoverDb>,
        session_id: &str,
        command: Option<&str>,
        success: bool,
    ) {
        self.consoles.executed(db, session_id, command, success);
    }

    fn console_closed(&self, session_id: &str) {
        self.consoles.close(session_id);
    }

    fn console_variables(&self, db: &DbSnapshot<'_>, session_id: &str) -> Vec<ConsoleVariable> {
        self.consoles.variables(db, session_id)
    }

    fn console_complete(
        &self,
        sandbox: &Sandbox,
        session_id: &str,
        code: &str,
        offset: TextSize,
    ) -> Option<lsp::CompletionList> {
        self.consoles.complete(sandbox, session_id, code, offset)
    }

    fn run_refactoring(
        &self,
        sandbox: &Sandbox,
        run: &RefactoringRun<'_>,
    ) -> RefactoringRunOutcome {
        refactoring::run(sandbox, run)
    }

    fn cargo_workspace(&self, db: &DbSnapshot<'_>) -> CargoWorkspaceResult {
        cargo::workspace(db)
    }

    fn attach_cargo_project(&self, db: &Arc<RoverDb>, manifest_path: &str) -> Result<(), String> {
        cargo::attach(db, manifest_path)
    }

    fn detach_cargo_project(&self, db: &Arc<RoverDb>, manifest_path: &str) -> bool {
        cargo::detach(db, manifest_path)
    }

    fn modify_features(
        &self,
        db: &Arc<RoverDb>,
        manifest_path: &str,
        package_id: &str,
        features: &[String],
        state: FeatureState,
    ) -> bool {
        cargo::modify_features(db, manifest_path, package_id, features, state)
    }

    fn reset_features(
        &self,
        db: &Arc<RoverDb>,
        manifest_path: &str,
        package_id: Option<&str>,
    ) -> bool {
        cargo::reset_features(db, manifest_path, package_id)
    }

    fn cargo_attach_candidates(&self, db: &Arc<RoverDb>) -> Vec<CargoAttachCandidate> {
        cargo::attach_candidates(db)
    }

    fn toggle_cargo_feature(&self, db: &Arc<RoverDb>, args: &ToggleCargoFeatureArgs) -> bool {
        cargo::toggle_feature(db, args)
    }

    fn run_target(&self, db: &DbSnapshot<'_>, params: &CargoRunTargetParams) -> Option<Runnable> {
        let profile = params
            .profile
            .clone()
            .or_else(|| self.options().runnables.profile);
        cargo::run_target(db, params, profile.as_deref())
    }

    fn cargo_lenses(&self, db: &DbSnapshot<'_>, file_id: FileId) -> Vec<CargoLens> {
        cargo::lenses(db, file_id)
    }

    fn banners(&self, db: &DbSnapshot<'_>, open_files: &[FileId]) -> Vec<Banner> {
        cargo::banners(db, open_files)
    }

    fn configure_toolchain(
        &self,
        db: &Arc<RoverDb>,
        toolchain_path: Option<&str>,
        explicit_path_to_stdlib: Option<&str>,
    ) -> Result<(), String> {
        cargo::configure_toolchain(db, toolchain_path, explicit_path_to_stdlib)
    }

    fn console_launch(
        &self,
        db: &Arc<RoverDb>,
        manifest_path: Option<&str>,
    ) -> Result<ConsoleLaunch, ConsoleLaunchError> {
        cargo::console_launch(db, manifest_path)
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
        ProjectEvent::Loaded {
            projects,
            files,
            pending,
        } => {
            let failed = projects
                .iter()
                .any(|it| it.error.is_some() || !it.warnings.is_empty());
            let mut message = format!("Loaded {} Cargo project(s), {files} files", projects.len());
            if pending > 0 {
                message.push_str(&format!(", loading {pending} more"));
            }
            if !projects.is_empty() {
                let details: Vec<String> = projects.iter().map(ToString::to_string).collect();
                message.push_str(": ");
                message.push_str(&details.join("; "));
            }
            let health = if failed { Health::Warning } else { Health::Ok };
            notifier.status(health, pending == 0, Some(message));
            notifier.notify::<CargoProjectsChanged>(CargoProjectsChangedParams {
                project_count: u32::try_from(projects.len()).unwrap_or(u32::MAX),
            });
            notifier.refresh();
        }
        ProjectEvent::Failed { message } => {
            notifier.status(Health::Warning, true, Some(message.clone()));
            notifier.show_message(lsp::MessageType::WARNING, message);
            notifier.refresh();
        }
        ProjectEvent::Message { message } => {
            notifier.show_message(lsp::MessageType::INFO, message);
        }
    }
}
