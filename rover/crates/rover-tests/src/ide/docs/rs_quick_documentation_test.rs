//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/docs/RsQuickDocumentationTest.kt

use rover_base::text::TextSize;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsConstant, RsPathType};
use rover_test_harness::fixture::TestFixture;
use rover_test_harness::hooks::{ResolveOutcome, expect_hook};
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::regex::Regex;
use rover_test_harness::util::trim_indent;

const CLASS: &str = "RsQuickDocumentationTest";

pub fn register(runner: &mut CorpusRunner) {
    runner.register_ported(
        CLASS,
        "test primitive type doc in stdlib",
        test_primitive_type_doc_in_stdlib,
    );
    runner.register_ported(
        CLASS,
        "test keyword doc in stdlib",
        test_keyword_doc_in_stdlib,
    );
}

/// The `RsConstant` the path at the `//^` marker resolves to, opened in the editor:
/// `element.reference?.resolve() as? RsConstant` and `openFileInEditor(const.containingFile)`.
fn open_resolved_constant(fixture: &mut TestFixture) -> RsConstant {
    let offset = fixture.find_marker("^").offset;
    let element = expect_hook(fixture.hooks().resolve_reference_of(
        fixture.db(),
        fixture.file_id(),
        offset,
        "RsPath",
        false,
    ))
    .expect("no reference at the marker");
    let ResolveOutcome::Resolved(resolved) = element.resolved else {
        panic!("Failed to resolve `{}`", element.text);
    };
    let file_id = fixture
        .vfs()
        .file_id(&resolved.file)
        .expect("the resolved file is interned");
    let root = fixture
        .db()
        .rust_syntax(file_id)
        .expect("the resolved file is a Rust file");
    let constant = resolved
        .key
        .and_then(|key| key.to_node(&root))
        .and_then(RsConstant::cast)
        .unwrap_or_else(|| panic!("Failed to resolve `{}` to a constant", element.text));
    fixture.open_file_id_in_editor(file_id);
    constant
}

/// `doTestRegex(code, expected) { ... }`: the documentation generated for the element at the
/// offset `find_offset` gives for the resolved constant matches `expected`.
fn do_test_regex(
    ctx: &MethodContext<'_>,
    code: &str,
    expected: &str,
    find_offset: fn(&RsConstant) -> TextSize,
) {
    let expected =
        Regex::new(&format!(r"\A(?ms:{})\z", trim_indent(expected))).expect("a valid regex");
    ctx.run(|fixture| {
        fixture.configure_by_text(code);
        let constant = open_resolved_constant(fixture);
        let offset = find_offset(&constant);
        fixture.editor_mut().move_caret_to_offset(offset);
        let actual = expect_hook(
            fixture
                .hooks()
                .documentation(fixture.db(), fixture.editor()),
        )
        .expect("no documentation");
        assert!(
            expected.is_match(&actual),
            "`{actual}` doesn't match `{expected}`"
        );
    });
}

fn test_primitive_type_doc_in_stdlib(ctx: &MethodContext<'_>) {
    do_test_regex(
        ctx,
        r#"
        const C: u32 = std::f64::DIGITS;
                                //^
    "#,
        r#"
        <div class='definition'><pre>std
        primitive type <b>u32</b></pre></div><div class='content'><p>.+</p></div>
    "#,
        |constant| {
            let path = constant
                .syntax()
                .children()
                .find_map(RsPathType::cast)
                .and_then(|it| it.syntax().first_child())
                .expect("the type of the constant is a path");
            path.text_range().start()
        },
    );
}

fn test_keyword_doc_in_stdlib(ctx: &MethodContext<'_>) {
    do_test_regex(
        ctx,
        r#"
        const C: u32 = std::f64::DIGITS;
                                //^
    "#,
        r#"
        <div class='definition'><pre>std
        keyword <b>const</b></pre></div><div class='content'><p>.+</p></div>
    "#,
        |constant| {
            constant
                .syntax()
                .children_with_tokens()
                .find(|it| it.kind() == SyntaxKind::CONST.raw())
                .expect("the constant has a `const` keyword")
                .text_range()
                .start()
        },
    );
}
