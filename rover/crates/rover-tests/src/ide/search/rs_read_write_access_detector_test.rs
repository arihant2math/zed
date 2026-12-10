//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/search/RsReadWriteAccessDetectorTest.kt

use rover_core::psi::element::{PsiElement, PsiNode, RsNode};
use rover_core::resolve::ref_::reference_of;
use rover_ide::framework::ReadWriteAccess;
use rover_ide::search::RsReadWriteAccessDetector;
use rover_syntax::generated::SyntaxKind;
use rover_test_harness::fixture::TestFixture;
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported};
use rover_test_harness::util::trim_indent;

use crate::engine::resolve::innermost_at;

const CLASS: &str = "RsReadWriteAccessDetectorTest";

/// The kinds of elements implementing `RsReferenceElement`.
const REFERENCE_ELEMENT_KINDS: &[SyntaxKind] = &[
    SyntaxKind::PATH,
    SyntaxKind::LIFETIME,
    SyntaxKind::PAT_BINDING,
    SyntaxKind::PAT_FIELD_FULL,
    SyntaxKind::EXTERN_CRATE_ITEM,
    SyntaxKind::MOD_DECL_ITEM,
    SyntaxKind::BINARY_OP,
    SyntaxKind::STRUCT_LITERAL_FIELD,
    SyntaxKind::LABEL,
    SyntaxKind::INDEX_EXPR,
    SyntaxKind::FIELD_LOOKUP,
    SyntaxKind::METHOD_CALL,
    SyntaxKind::MACRO_REFERENCE,
    SyntaxKind::MACRO_BODY_IDENT,
    SyntaxKind::MACRO_BODY_QUOTE_IDENT,
];

pub fn register(runner: &mut CorpusRunner) {
    runner.register(CLASS, "doTest", do_test_driver);
}

fn do_test_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let code = ctx.call.string(0)?;
    ctx.base().run(|fixture| do_test(fixture, code));
    Ok(())
}

/// `findElementAndDataInEditor<RsReferenceElement>()`.
#[track_caller]
fn find_reference_element_and_data_in_editor(fixture: &TestFixture) -> (PsiNode<RsNode>, String) {
    let marker = fixture.find_marker("^");
    let element = innermost_at(fixture.db(), fixture.file_id(), marker.offset, |it| {
        SyntaxKind::from_raw(it.raw_kind())
            .is_some_and(|kind| REFERENCE_ELEMENT_KINDS.contains(&kind))
    })
    .expect("the opened file is a Rust file")
    .expect("No `RsReferenceElement` at the `^` marker");
    (element, marker.data)
}

fn do_test(fixture: &mut TestFixture, code: &str) {
    fixture.inline_main(&trim_indent(code));
    let (element, data) = find_reference_element_and_data_in_editor(fixture);
    let db = fixture.db();
    let reference = reference_of(db, &element)
        .unwrap_or_else(|| panic!("Failed to get reference for `{}`", element.text(db)));
    let definition = reference.resolve(db).expect("Element not resolved").psi();
    let detector = RsReadWriteAccessDetector;
    assert!(detector.is_read_write_accessible(&definition));

    let expected_access = match data.as_str() {
        "read" => ReadWriteAccess::Read,
        "write" => ReadWriteAccess::Write,
        "read_write" => ReadWriteAccess::ReadWrite,
        _ => panic!("Unknown access type: {data}"),
    };
    let actual_access = detector.get_reference_access(db, &definition, reference.as_ref());
    assert_eq!(expected_access, actual_access);
}
