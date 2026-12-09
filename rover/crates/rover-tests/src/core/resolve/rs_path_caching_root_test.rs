//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/resolve/RsPathCachingRootTest.kt

use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::PsiElementExt;
use rover_core::resolve::ref_::rs_path_reference_impl::RsPathReferenceImpl;
use rover_core::types::extensions::ExtensionsRsTypeReferenceExt;
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsPath, RsTypeReference};
use rover_test_harness::fixture::TestFixture;
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported};
use rover_test_harness::util::trim_indent;

use crate::engine::resolve::innermost_at;
use crate::psi_util::{find_element_at_offset, find_element_in_editor};

const CLASS: &str = "RsPathCachingRootTest";

pub fn register(runner: &mut CorpusRunner) {
    runner.register(CLASS, "doTest", do_test_driver);
    runner.register(
        CLASS,
        "checkCachingRootIsNull",
        check_caching_root_is_null_driver,
    );
}

/// `doTest(code, testWithStub = true)`.
fn do_test_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let code = ctx.call.string(0)?;
    let test_with_stub = ctx.call.named_bool("testWithStub").unwrap_or(true);
    ctx.base()
        .run(|fixture| do_test(fixture, code, test_with_stub));
    Ok(())
}

/// `checkCachingRootIsNull(code)`.
fn check_caching_root_is_null_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let code = ctx.call.string(0)?;
    ctx.base().run(|fixture| {
        fixture.inline_main(code);
        let path = find_element_in_editor::<RsPath>(fixture);
        let root = RsPathReferenceImpl::get_root_caching_element(fixture.db(), &path);
        assert!(root.is_none(), "Expected no caching root, got {root:?}");
    });
    Ok(())
}

/// `findElementAndDataInEditor<RsElement>(marker).first`.
#[track_caller]
fn find_rs_element_in_editor(fixture: &TestFixture, marker: &str) -> AnyRsElement {
    let offset = fixture.find_marker(marker).offset;
    innermost_at(fixture.db(), fixture.file_id(), offset, |it| {
        AnyRsElement::from_psi_node(it.clone()).is_some()
    })
    .expect("the opened file is a Rust file")
    .and_then(AnyRsElement::from_psi_node)
    .unwrap_or_else(|| panic!("No `RsElement` at the `{marker}` marker"))
}

fn do_test(fixture: &mut TestFixture, code: &str, test_with_stub: bool) {
    let trimmed_code = trim_indent(code);
    fixture.inline_main(&trimmed_code);
    let paths: Vec<PsiNode<RsPath>> = fixture
        .find_markers("^")
        .iter()
        .map(|marker| find_element_at_offset::<RsPath>(fixture, marker.offset))
        .collect();
    let root = find_rs_element_in_editor(fixture, "X");
    do_test_with_root_and_paths(fixture.db(), root.clone(), paths.clone());

    if test_with_stub {
        let db = fixture.db().clone();
        let stub_index = |psi: &PsiNode<RsNode>| {
            psi.stub(&db)
                .unwrap_or_else(|| panic!("{psi:?} is not stub-based"))
                .id()
        };
        let path_indices: Vec<_> = paths.iter().map(|it| stub_index(&it.upcast())).collect();
        let root_index = stub_index(&root.psi());

        fixture.check_ast_not_loaded(|_| true);
        let file = fixture.write_file("lib.rs", &trimmed_code);
        let file_stub = db.file_stub(file).expect("Stub tree is null");
        let stub_paths = path_indices
            .into_iter()
            .map(|index| {
                PsiNode::<RsPath>::from_stub_tree(file, &file_stub, index)
                    .unwrap_or_else(|| panic!("Stub #{index:?} is not an `RsPath`"))
            })
            .collect();
        let stub_root = PsiNode::<RsNode>::from_stub_tree(file, &file_stub, root_index)
            .and_then(AnyRsElement::from_psi_node)
            .unwrap_or_else(|| panic!("Stub #{root_index:?} is not an `RsElement`"));
        do_test_with_root_and_paths(&db, stub_root, stub_paths);
    }
}

fn do_test_with_root_and_paths(
    db: &RoverDb,
    raw_root: AnyRsElement,
    raw_paths: Vec<PsiNode<RsPath>>,
) {
    let mut paths = raw_paths;
    let root = match raw_root.cast::<PsiNode<RsPath>>() {
        Some(raw_root_path)
            if raw_root
                .parent(db)
                .is_some_and(|parent| parent.kind() == SyntaxKind::PATH_TYPE) =>
        {
            paths.push(raw_root_path);
            raw_root
                .parent(db)
                .and_then(AnyRsElement::from_psi_node)
                .expect("invariant: `RsPathType` is an `RsElement`")
        }
        _ => raw_root,
    };
    for path in &paths {
        let actual_root = RsPathReferenceImpl::get_root_caching_element(db, path);
        assert!(
            actual_root.as_ref() == Some(&root),
            "Unexpected caching root for element `{}`. Expected `{}`, got `{}`",
            path.text(db),
            root.psi().text(db),
            text_of(db, actual_root.as_ref()),
        );
    }
    let mut path_set = Vec::new();
    for path in paths {
        if !path_set.contains(&path) {
            path_set.push(path);
        }
    }
    if let Some(root_path) = root.cast::<PsiNode<RsPath>>()
        && !path_set.contains(&root_path)
    {
        let actual_root = RsPathReferenceImpl::get_root_caching_element(db, &root_path);
        assert!(
            actual_root.as_ref() == Some(&root),
            "Unexpected caching root for the root itself. Expected `{}`, got `{}`",
            root.psi().text(db),
            text_of(db, actual_root.as_ref()),
        );
        path_set.push(root_path);
    }

    let collected_paths = RsPathReferenceImpl::collect_nested_paths_from_root(db, &root);
    check_same_paths(db, &path_set, collected_paths);

    let collected_paths2 = root
        .stub_descendants_of_type_or_self::<PsiNode<RsPath>>(db)
        .into_iter()
        .filter(|it| RsPathReferenceImpl::get_root_caching_element(db, it).as_ref() == Some(&root))
        .collect();
    check_same_paths(db, &path_set, collected_paths2);

    if let Some(type_reference) = root.cast::<PsiNode<RsTypeReference>>() {
        type_reference.raw_type(db);
    }
}

fn text_of(db: &RoverDb, element: Option<&AnyRsElement>) -> String {
    element.map_or_else(|| "null".to_owned(), |it| it.psi().text(db))
}

/// `if (expected != actual.toSet()) assertEquals(...)` with the paths joined by lines.
fn check_same_paths(db: &RoverDb, expected: &[PsiNode<RsPath>], actual: Vec<PsiNode<RsPath>>) {
    let mut actual_set: Vec<PsiNode<RsPath>> = Vec::new();
    for path in actual {
        if !actual_set.contains(&path) {
            actual_set.push(path);
        }
    }
    let same =
        expected.len() == actual_set.len() && expected.iter().all(|it| actual_set.contains(it));
    if !same {
        let join = |paths: &[PsiNode<RsPath>]| {
            paths
                .iter()
                .map(|it| it.text(db))
                .collect::<Vec<_>>()
                .join("\n")
        };
        assert_eq!(join(expected), join(&actual_set));
    }
}
