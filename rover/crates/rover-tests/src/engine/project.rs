//! Project setup: the engine services of a fresh fixture, macro expansion and testmarks.

use std::sync::{Arc, LazyLock};

use parking_lot::Mutex;
use rover_base::ids::FileId;
use rover_base::openapiext::Testmark;
use rover_base::text::TextSize;
use rover_cargo::project::settings::{
    RsExternalLinterProjectSettingsService, RustfmtProjectSettingsService,
};
use rover_core::crate_::CrateGraphService;
use rover_core::crate_::impl_::CrateGraphServiceImpl;
use rover_core::macros::macro_expansion_manager::{
    MacroExpansionScope as EngineScope, MacroExpansionUnitTestDisposable, macro_expansion_manager,
};
use rover_core::psi::element::{FromPsiNode, PsiNode, RsNode};
use rover_core::psi::ext::{AnyRsPossibleMacroCall, RsPossibleMacroCallExt};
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
