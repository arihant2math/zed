//! Project setup: the engine services of a fresh fixture, macro expansion and testmarks.

use std::cell::RefCell;
use std::sync::{Arc, LazyLock};

use camino::Utf8PathBuf;
use parking_lot::Mutex;
use rover_base::ids::FileId;
use rover_base::openapiext::Testmark;
use rover_base::text::{TextRange, TextSize};
use rover_cargo::project::settings::{
    RsExternalLinterProjectSettingsService, RustfmtProjectSettingsService,
};
use rover_core::crate_::CrateGraphService;
use rover_core::crate_::impl_::CrateGraphServiceImpl;
use rover_core::macros::errors::{
    DeclMacroExpansionError, MacroExpansionAndParsingError, MacroExpansionError,
};
use rover_core::macros::macro_expansion_manager::{
    MacroExpansionManagerExt, MacroExpansionScope as EngineScope, MacroExpansionUnitTestDisposable,
    macro_expansion_manager,
};
use rover_core::macros::proc::ProcMacroServerPool;
use rover_core::macros::{
    FunctionLikeMacroExpander, MacroExpansion, MacroExpansionMacroExpanderExt, RsExpandedElement,
    RsMacroDataWithHash,
};
use rover_core::psi::element::{FromPsiNode, PsiNode, RsNode};
use rover_core::psi::ext::{
    AnyRsElement, AnyRsPossibleMacroCall, RsElementExt, RsMacroCallExt, RsPossibleMacroCall,
    RsPossibleMacroCallExt,
};
use rover_db::RoverDb;
use rover_ide::folding::RsCodeFoldingSettings;
use rover_ide::folding::impl_::RsCodeFoldingSettingsImpl;
use rover_ide::framework::find_element_at;
use rover_syntax::ast_traits::AstNode;
use rover_test_harness::fixture::TestFixture;
use rover_test_harness::hooks::{HookError, HookResult, MacroExpansionScope};
use rustc_hash::FxHashMap;

include!(concat!(env!("OUT_DIR"), "/testmarks.rs"));

/// The macro expansion engine started for a fixture, stopped when the fixture is disposed.
#[derive(Default)]
struct MacroExpansionSession(Mutex<Option<MacroExpansionUnitTestDisposable>>);

pub fn on_project_created(fixture: &TestFixture) {
    fixture
        .cargo_projects()
        .set_proc_macro_expander_locator(Arc::new(|toolchain, sysroot| {
            ProcMacroServerPool::find_expander_executable_path(toolchain.as_ref(), sysroot)
                .and_then(|it| Utf8PathBuf::from_path_buf(it).ok())
        }));
    let db = fixture.db();
    let crate_graph: Arc<dyn CrateGraphService> = Arc::new(CrateGraphServiceImpl::new(db));
    db.register_service(crate_graph);
    db.register_service(Arc::new(RustfmtProjectSettingsService::default()));
    db.register_service(Arc::new(RsExternalLinterProjectSettingsService::default()));
    let folding: Arc<dyn RsCodeFoldingSettings> = Arc::new(RsCodeFoldingSettingsImpl::default());
    db.register_service(folding);
}

pub fn on_project_disposed(fixture: &TestFixture) {
    let db = fixture.db();
    let session = db
        .try_service::<MacroExpansionSession>()
        .and_then(|it| it.0.lock().take());
    if let Some(session) = session {
        session.dispose(db);
    }
}

/// `setUnitTestExpansionModeAndDirectory`. The expansions are never stored on disk: tests run in
/// parallel processes that must not share expansion storages.
pub fn set_macro_expansion_scope(
    db: &RoverDb,
    scope: MacroExpansionScope,
    _cache_key: &str,
) -> HookResult<()> {
    let scope = match scope {
        MacroExpansionScope::All => EngineScope::All,
        MacroExpansionScope::Workspace => EngineScope::Workspace,
        MacroExpansionScope::None => EngineScope::None,
    };
    let disposable = macro_expansion_manager(db)
        .set_unit_test_expansion_mode_and_directory(db, scope, "", false);
    let previous = db
        .service_or_register(|| Arc::new(MacroExpansionSession::default()))
        .0
        .lock()
        .replace(disposable);
    if let Some(previous) = previous {
        previous.dispose(db);
    }
    Ok(())
}

pub fn set_macro_expansion_enabled(db: &RoverDb, enabled: bool) -> HookResult<()> {
    macro_expansion_manager(db).set_macro_expansion_enabled(enabled);
    Ok(())
}

pub fn update_macro_expansions(db: &RoverDb) -> HookResult<()> {
    macro_expansion_manager(db).update_in_unit_test_mode(db);
    Ok(())
}

/// The expansion of the innermost macro call at `offset`.
pub fn expand_macro_at(db: &RoverDb, file: FileId, offset: TextSize) -> HookResult<String> {
    let root = db
        .rust_syntax(file)
        .ok_or_else(|| HookError::Failed("not a Rust file".to_owned()))?;
    let token = find_element_at(&root, offset)
        .ok_or_else(|| HookError::Failed(format!("no element at {offset:?}")))?;
    let call = token
        .parent_ancestors()
        .find_map(|node| AnyRsPossibleMacroCall::from_psi_node(PsiNode::new(RsNode::from(node))))
        .ok_or_else(|| HookError::Failed("no macro call at the caret".to_owned()))?;
    let expansion = call
        .expansion(db)
        .ok_or_else(|| HookError::Failed("the macro call is not expanded".to_owned()))?;
    Ok(expansion.file.syntax_node(db).syntax().text().to_string())
}

/// The possible macro calls of a file with their ranges, in preorder.
fn possible_macro_calls(
    db: &RoverDb,
    file: FileId,
) -> HookResult<Vec<(TextRange, AnyRsPossibleMacroCall)>> {
    let root = db
        .rust_syntax(file)
        .ok_or_else(|| HookError::Failed("not a Rust file".to_owned()))?;
    Ok(root
        .descendants()
        .filter_map(|node| {
            let range = node.text_range();
            AnyRsPossibleMacroCall::from_psi_node(PsiNode::new(RsNode::from(node)))
                .map(|call| (range, call))
        })
        .collect())
}

pub fn macro_calls(db: &RoverDb, file: FileId) -> HookResult<Vec<TextRange>> {
    Ok(possible_macro_calls(db, file)?
        .into_iter()
        .filter(|(_, call)| call.is_macro_call(db))
        .map(|(range, _)| range)
        .collect())
}

pub fn expand_macro_recursively(
    db: &RoverDb,
    file: FileId,
    range: TextRange,
) -> HookResult<String> {
    let call = possible_macro_calls(db, file)?
        .into_iter()
        .find_map(|(it, call)| (it == range).then_some(call))
        .ok_or_else(|| HookError::Failed(format!("no macro call at {range:?}")))?;
    let error = RefCell::new(None);
    let expanded = call.expand_macros_recursively(db, u32::MAX, false, &|db, call| {
        expand_macro_or_fail(db, call)
            .map_err(|message| *error.borrow_mut() = Some(message))
            .ok()
    });
    match error.into_inner() {
        Some(message) => Err(HookError::Failed(message)),
        None => Ok(expanded),
    }
}

/// `RsMacroExpansionTestBase.expandMacroOrFail`: expands `call` without the expansion cache,
/// placing the expanded elements into the context of the call.
fn expand_macro_or_fail(
    db: &RoverDb,
    call: &AnyRsPossibleMacroCall,
) -> Result<MacroExpansion, String> {
    let path = || {
        call.path(db)
            .map_or_else(|| "null".to_owned(), |path| path.text(db))
    };
    let def = call
        .resolve_to_macro_without_psi_with_err(db, false)
        .map_err(|error| format!("Failed to resolve macro `{}`: {error:?}", path()))?;
    let crate_ = call.containing_crate(db);
    if crate_.is_fake() {
        return Err("Invalid `containingCrate` for the macro call".to_owned());
    }
    let expansion = FunctionLikeMacroExpander::for_crate(db, &crate_)
        .expand_macro(
            db,
            &RsMacroDataWithHash::new(def.data, None),
            call,
            true,
            false,
        )
        .map_err(|error| {
            format!(
                "Failed to expand macro `{}`: {}",
                path(),
                format_expansion_error(db, call, &error)
            )
        })?;
    let context = call
        .context_to_set_for_expansion(db)
        .and_then(AnyRsElement::from_psi_node);
    for element in expansion.elements() {
        if let Some(context) = &context {
            element.set_context(db, context);
        }
        element.set_expanded_from(db, call);
    }
    Ok(expansion)
}

fn format_expansion_error(
    db: &RoverDb,
    call: &AnyRsPossibleMacroCall,
    error: &MacroExpansionAndParsingError<MacroExpansionError>,
) -> String {
    match error {
        MacroExpansionAndParsingError::ExpansionError(MacroExpansionError::Decl(error)) => {
            format_decl_macro_error(db, call, error)
        }
        MacroExpansionAndParsingError::ExpansionError(error) => error.to_string(),
        MacroExpansionAndParsingError::ParsingError {
            expansion_text,
            context,
        } => format!("can't parse expansion text `{expansion_text}` as {context:?}"),
        MacroExpansionAndParsingError::MacroCallSyntaxError => {
            "there is a syntax error in the macro call".to_owned()
        }
    }
}

fn format_decl_macro_error(
    db: &RoverDb,
    call: &AnyRsPossibleMacroCall,
    error: &DeclMacroExpansionError,
) -> String {
    match error {
        DeclMacroExpansionError::Matching(errors) => {
            let body = match call {
                AnyRsPossibleMacroCall::MacroCall(call) => call.macro_body(db),
                AnyRsPossibleMacroCall::MetaItem(_) => None,
            }
            .unwrap_or_default();
            let mut message = "no matching patterns:".to_owned();
            for (i, error) in errors.iter().enumerate() {
                let tail: String = usize::try_from(error.offset_in_call_body)
                    .ok()
                    .and_then(|offset| body.get(offset..))
                    .unwrap_or_default()
                    .chars()
                    .take(10)
                    .collect();
                message.push_str(&format!("\n\t#{} {error} at `{tail}`", i + 1));
            }
            message
        }
        DeclMacroExpansionError::DefSyntax => "syntax error in the macro definition".to_owned(),
        DeclMacroExpansionError::TooLargeExpansion => "too large expansion".to_owned(),
    }
}

/// The testmark of a Kotlin testmark object path like `TypeInferenceMarks.MethodPickDerefOrder`
/// or `MacroExpansionManager.Testmarks.TooDeepExpansion`: the engine names testmarks either by
/// the Kotlin object and mark, or by the mark alone.
pub fn testmark(kotlin: &str) -> Option<&'static Testmark> {
    static TESTMARKS: LazyLock<FxHashMap<&'static str, &'static Testmark>> = LazyLock::new(|| {
        TESTMARK_NAMES
            .iter()
            .map(|name| (*name, &*Box::leak(Box::new(Testmark::new(name)))))
            .collect()
    });
    let segments: Vec<&str> = kotlin.split('.').collect();
    let without_testmarks: Vec<&str> = segments
        .iter()
        .copied()
        .filter(|it| *it != "Testmarks" && *it != "TestMarks")
        .collect();
    let mut candidates = Vec::new();
    for parts in [&segments, &without_testmarks] {
        for start in 0..parts.len() {
            candidates.push(parts[start..].join("."));
        }
    }
    candidates
        .iter()
        .find_map(|it| TESTMARKS.get(it.as_str()).copied())
}
