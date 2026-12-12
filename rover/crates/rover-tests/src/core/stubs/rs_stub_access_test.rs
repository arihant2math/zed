//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/stubs/RsStubAccessTest.kt

use std::collections::VecDeque;

use rover_base::icons::RsIcon;
use rover_base::ids::FileId;
use rover_core::presentation::utils::get_presentation;
use rover_core::psi::element::{AnyRsNamedElement, FromPsiNode, PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::*;
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsConstant, RsEnumItem, RsEnumVariant, RsExternCrateItem, RsFunction, RsImplItem, RsMacro2,
    RsModDeclItem, RsModItem, RsNamedFieldDecl, RsPatBinding, RsSelfParameter, RsStructItem,
    RsTraitAlias, RsTraitItem, RsTupleFieldDecl, RsTypeAlias,
};
use rover_test_harness::fixture::TestFixture;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::register_ported;
use rover_test_harness::util::test_resources_dir;
use walkdir::WalkDir;

const DATA_PATH: &str = "org/rust/lang/core/stubs/fixtures";

/// `Iconable.ICON_FLAG_VISIBILITY`.
const ICON_FLAG_VISIBILITY: u32 = 0x0002;

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(
        runner,
        "RsStubAccessTest",
        [
            test_presentation_does_not_need_ast,
            test_getting_reference_does_not_need_ast,
            test_inner_outer_attributes_does_not_need_ast,
            test_parent_works_correctly_for_stubbed_elements,
        ]
    );
}

/// `setUp`: `myFixture.copyDirectoryToProject(".", "src")`; returns the copied files.
fn copy_fixtures_to_project(fixture: &TestFixture) -> Vec<FileId> {
    let root = test_resources_dir().join(DATA_PATH);
    WalkDir::new(&root)
        .sort_by_file_name()
        .into_iter()
        .map(|entry| entry.expect("the test data directory is readable"))
        .filter(|entry| entry.file_type().is_file())
        .map(|entry| {
            let relative = entry
                .path()
                .strip_prefix(&root)
                .expect("invariant: the entry is below the root");
            let text = std::fs::read_to_string(entry.path()).expect("the test data is readable");
            fixture.write_file(&relative.to_string_lossy(), &text)
        })
        .collect()
}

fn run(ctx: &MethodContext<'_>, body: impl Fn(&mut TestFixture, &[FileId])) {
    ctx.run(|fixture| {
        let files = copy_fixtures_to_project(fixture);
        body(fixture, &files);
    });
}

/// `PsiElement.getIcon(flags)`; `None` for elements without an icon of their own.
fn get_icon(db: &RoverDb, psi: &PsiNode<RsNode>, flags: u32) -> Option<RsIcon> {
    let icon = match psi.kind() {
        SyntaxKind::CONSTANT => RsAbstractable::icon(&psi.cast::<RsConstant>()?, db, flags, true),
        SyntaxKind::FUNCTION => RsAbstractable::icon(&psi.cast::<RsFunction>()?, db, flags, true),
        SyntaxKind::TYPE_ALIAS => {
            RsAbstractable::icon(&psi.cast::<RsTypeAlias>()?, db, flags, true)
        }
        SyntaxKind::ENUM_ITEM => psi.cast::<RsEnumItem>()?.icon(db, flags),
        SyntaxKind::ENUM_VARIANT => psi.cast::<RsEnumVariant>()?.icon(db, flags),
        SyntaxKind::EXTERN_CRATE_ITEM => psi.cast::<RsExternCrateItem>()?.icon(db, flags),
        SyntaxKind::IMPL_ITEM => psi.cast::<RsImplItem>()?.icon(db, flags),
        SyntaxKind::MACRO_2 => psi.cast::<RsMacro2>()?.icon_with_visibility(
            db,
            flags,
            rover_base::icons::RsIcons::MACRO2,
        ),
        SyntaxKind::MOD_DECL_ITEM => psi.cast::<RsModDeclItem>()?.icon(db, flags),
        SyntaxKind::MOD_ITEM => psi.cast::<RsModItem>()?.icon(db, flags),
        SyntaxKind::NAMED_FIELD_DECL => psi.cast::<RsNamedFieldDecl>()?.icon(db, flags),
        SyntaxKind::PAT_BINDING => psi.cast::<RsPatBinding>()?.icon(db, flags),
        SyntaxKind::SELF_PARAMETER => psi.cast::<RsSelfParameter>()?.icon(db, flags),
        SyntaxKind::STRUCT_ITEM => psi.cast::<RsStructItem>()?.icon(db, flags),
        SyntaxKind::TRAIT_ALIAS => psi.cast::<RsTraitAlias>()?.icon(db, flags),
        SyntaxKind::TRAIT_ITEM => psi.cast::<RsTraitItem>()?.icon(db, flags),
        SyntaxKind::TUPLE_FIELD_DECL => psi.cast::<RsTupleFieldDecl>()?.icon(db, flags),
        SyntaxKind::FILE => return get_presentation(db, psi).icon,
        _ => return None,
    };
    Some(icon)
}

/// Runs `block` on the stub-backed elements of type `T` of the project files while loading
/// any syntax tree fails the test.
fn process_stubs_without_ast_access<T: FromPsiNode>(
    fixture: &TestFixture,
    files: &[FileId],
    mut block: impl FnMut(&RoverDb, T),
) {
    fixture.check_ast_not_loaded(|_| true);
    let db = fixture.db();

    let mut work = VecDeque::new();
    for &file in files {
        let stub = RsFile::from_file_id(db, file)
            .and_then(|it| it.stub(db))
            .expect("the file has a stub");
        work.push_front(stub);
    }

    let mut processed = 0;
    let mut visited = 0;
    while let Some(stub) = work.pop_front() {
        visited += 1;
        if let Some(psi) = stub.psi::<RsNode>().and_then(T::from_psi_node) {
            block(db, psi);
            processed += 1;
        }
        work.extend(stub.children());
    }

    assert!(visited > 10);
    assert!(processed > 0);
}

fn test_presentation_does_not_need_ast(ctx: &MethodContext<'_>) {
    run(ctx, |fixture, files| {
        process_stubs_without_ast_access::<AnyRsNamedElement>(fixture, files, |db, element| {
            let psi = element.psi();
            get_icon(db, &psi, 0);
            get_icon(db, &psi, ICON_FLAG_VISIBILITY);
            element.name(db);
            let presentation = get_presentation(db, &element);
            let _ = (
                presentation.location_string,
                presentation.presentable_text,
                presentation.icon,
            );
        });
    });
}

fn test_getting_reference_does_not_need_ast(ctx: &MethodContext<'_>) {
    run(ctx, |fixture, files| {
        process_stubs_without_ast_access::<PsiNode<RsNode>>(fixture, files, |db, element| {
            element.reference(db);
        });
    });
}

fn test_inner_outer_attributes_does_not_need_ast(ctx: &MethodContext<'_>) {
    run(ctx, |fixture, files| {
        process_stubs_without_ast_access::<PsiNode<RsNode>>(fixture, files, |db, element| {
            if element.kind() != SyntaxKind::FILE
                && let Some(owner) = AnyRsInnerAttributeOwner::from_psi_node(element.clone())
            {
                owner.inner_attr_list(db);
            }
            if let Some(owner) = AnyRsOuterAttributeOwner::from_psi_node(element) {
                owner.outer_attr_list(db);
            }
        });
    });
}

fn test_parent_works_correctly_for_stubbed_elements(ctx: &MethodContext<'_>) {
    run(ctx, |fixture, files| {
        let mut parents_by_stub = Vec::new();
        process_stubs_without_ast_access::<PsiNode<RsNode>>(fixture, files, |db, element| {
            if let Some(parent) = element.parent(db) {
                parents_by_stub.push((element, parent));
            }
        });

        fixture.allow_ast_loading();

        let db = fixture.db();
        for (element, stub_parent) in parents_by_stub {
            let element = element.to_ast(db).expect("the element exists"); // force AST loading
            let parent = element.parent(db);
            assert!(
                parent.as_ref().map(PsiNode::node_key) == Some(stub_parent.node_key()),
                "parentByStub returned wrong result for {element:?}\n{}",
                element.text(db)
            );
        }
    });
}
