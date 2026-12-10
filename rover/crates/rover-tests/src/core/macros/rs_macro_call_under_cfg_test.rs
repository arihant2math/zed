//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/macros/RsMacroCallUnderCfgTest.kt

use rover_cargo::project::model::CargoProjectsService;
use rover_cargo::project::workspace::{FeatureState, PackageFeature};
use rover_core::macros::macro_expansion_manager::macro_expansion_manager;
use rover_core::psi::element::{FromPsiNode, PsiElement, PsiNode, RsFileNode};
use rover_core::psi::ext::RsReferenceElement;
use rover_core::psi::ext::rs_possible_macro_call::RsPossibleMacroCallExt;
use rover_core::psi::rs_file::RsFile;
use rover_db::{Change, RoverDb};
use rover_syntax::generated::nodes::{RsMacroCall, RsModDeclItem};
use rover_test_harness::file_tree::{FileTree, file_tree_from_text};
use rover_test_harness::fixture::TestFixture;
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported};
use rover_test_harness::util::{single_project, single_workspace};
use rustc_hash::FxHashSet;

use crate::engine::resolve::{element_at_marker, rust_root};

const CLASS: &str = "RsMacroCallUnderCfgTest";

pub fn register(runner: &mut CorpusRunner) {
    runner.register(
        CLASS,
        "checkResolvedOnlyWhenFeatureIsEnabled",
        check_resolved_only_when_feature_is_enabled,
    );
    runner.register(
        CLASS,
        "checkResolvedOnlyWhenFeatureIsEnabledByTree",
        check_resolved_only_when_feature_is_enabled_by_tree,
    );
}

/// `checkResolvedOnlyWhenFeatureIsEnabled(feature, code)`.
fn check_resolved_only_when_feature_is_enabled(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let feature = ctx.call.string(0)?;
    let code = ctx.call.string(1)?;
    ctx.base().run(|fixture| {
        check_resolved_only_when_feature_is_enabled_inner(fixture, feature, |fixture| {
            fixture.inline_main(code);
        });
    });
    Ok(())
}

/// `checkResolvedOnlyWhenFeatureIsEnabledByTree(feature, code)`.
fn check_resolved_only_when_feature_is_enabled_by_tree(
    ctx: &DriverContext<'_>,
) -> Result<(), Unsupported> {
    let feature = ctx.call.string(0)?;
    let tree: FileTree = file_tree_from_text(ctx.call.string(1)?);
    ctx.base().run(|fixture| {
        check_resolved_only_when_feature_is_enabled_inner(fixture, feature, |fixture| {
            fixture.create_and_open_file_with_caret_marker(&tree);
        });
    });
    Ok(())
}

fn check_resolved_only_when_feature_is_enabled_inner(
    fixture: &mut TestFixture,
    feature: &str,
    init: impl Fn(&mut TestFixture),
) {
    init(fixture);

    // Enabled -> Disabled -> Enabled
    assert!(is_resolved(fixture), "unresolved with the feature enabled");

    set_cargo_feature(fixture, feature, FeatureState::Disabled);
    assert!(
        !is_resolved(fixture),
        "resolved after disabling the feature"
    );
    assert!(
        has_unexpanded_macro_call(fixture),
        "all macro calls are expanded after disabling the feature"
    );

    set_cargo_feature(fixture, feature, FeatureState::Enabled);
    assert!(
        is_resolved(fixture),
        "unresolved after re-enabling the feature"
    );

    delete_project_files(fixture);
    set_cargo_feature(fixture, feature, FeatureState::Disabled);
    init(fixture);
    macro_expansion_manager(fixture.db()).reexpand(fixture.db());

    // Disabled -> Enabled
    assert!(
        !is_resolved(fixture),
        "resolved with the feature initially disabled"
    );
    assert!(
        has_unexpanded_macro_call(fixture),
        "all macro calls are expanded with the feature initially disabled"
    );

    set_cargo_feature(fixture, feature, FeatureState::Enabled);
    assert!(
        is_resolved(fixture),
        "unresolved after enabling the feature"
    );
}

/// `findElementWithDataAndOffsetInEditor<RsReferenceElement>("^")` followed by
/// `reference!!.resolve() != null`.
#[track_caller]
fn is_resolved(fixture: &TestFixture) -> bool {
    let db = fixture.db();
    let marker = fixture.find_marker("^");
    let element = element_at_marker(
        db,
        fixture.file_id(),
        marker.offset,
        fixture.config().follow_macro_expansions,
        |it| it.is_reference_element(),
    )
    .expect("the opened file is a Rust file")
    .expect("No `RsReferenceElement` at the marker");
    element
        .reference(db)
        .expect("the element has a reference")
        .resolve(db)
        .is_some()
}

/// `collectMacroCallsRecursively(myFixture.file).any { it.expansion == null }`.
fn has_unexpanded_macro_call(fixture: &TestFixture) -> bool {
    let db = fixture.db();
    let root = rust_root(db, fixture.file_id()).expect("the opened file is a Rust file");
    let file = RsFile::from_root(&root).expect("the root of a Rust file is a file");
    collect_macro_calls_recursively(db, file.psi_node())
        .iter()
        .any(|it| it.expansion(db).is_none())
}

/// The macro calls in `psi`, in the expansions of these calls and in the files of the module
/// declarations, recursively.
fn collect_macro_calls_recursively(
    db: &RoverDb,
    psi: &impl PsiElement,
) -> Vec<PsiNode<RsMacroCall>> {
    let mut calls = Vec::new();
    for call in psi.descendants_of_type::<PsiNode<RsMacroCall>>(db) {
        let nested = call
            .expansion(db)
            .map(|it| collect_macro_calls_recursively(db, it.file.psi_node()))
            .unwrap_or_default();
        calls.push(call);
        calls.extend(nested);
    }
    for mod_decl in psi.descendants_of_type::<PsiNode<RsModDeclItem>>(db) {
        let file = mod_decl
            .reference(db)
            .and_then(|it| it.resolve(db))
            .and_then(|it| PsiNode::<RsFileNode>::from_psi_node(it.psi().clone()));
        if let Some(file) = file {
            calls.extend(collect_macro_calls_recursively(db, &file));
        }
    }
    calls
}

/// `setCargoFeature(feature, newState)` of the single package of the single workspace. Light
/// tests expand macros on demand, so the expansions are brought up to date with the new state.
fn set_cargo_feature(fixture: &TestFixture, feature: &str, new_state: FeatureState) {
    let service: &dyn CargoProjectsService = fixture.cargo_projects().service().as_ref();
    let workspace = single_workspace(service);
    let mut packages = workspace.packages();
    let pkg = match (packages.next(), packages.next()) {
        (Some(pkg), None) => pkg,
        _ => panic!("Expected a single package in the workspace"),
    };
    let features = FxHashSet::from_iter([PackageFeature::new(pkg, feature)]);
    service.modify_features(&single_project(service), &features, new_state);
    fixture.update_macro_expansions();
}

/// `tempDirFixture.getFile(".")!!.children.forEach { it.delete(null) }`.
fn delete_project_files(fixture: &TestFixture) {
    let vfs = fixture.vfs();
    let root = vfs
        .find_file(fixture.project_dir())
        .expect("the project directory exists");
    let mut change = Change::new();
    for child in root.children() {
        change.delete_file(child.path());
    }
    fixture
        .db()
        .apply_change(change)
        .expect("the project files are deleted");
}
