//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/typing/RsBraceMatcherTest.kt

use rover_base::text::TextSize;
use rover_ide::framework::find_element_at;
use rover_syntax::red::SyntaxNode;
use rover_test_harness::fixture::TestFixture;
use rover_test_harness::hooks::expect_hook;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::util::trim_indent;

pub fn register(runner: &mut CorpusRunner) {
    runner.register_ported(
        "RsBraceMatcherTest",
        "test match angle brackets",
        test_match_angle_brackets,
    );
}

/// `myFixture.file.findElementAt(offset)!!.parent!!`.
fn parent_at(fixture: &TestFixture, offset: usize) -> SyntaxNode {
    let root = fixture
        .db()
        .rust_syntax(fixture.file_id())
        .expect("a Rust file");
    find_element_at(&root, TextSize::try_from(offset).expect("a small file"))
        .and_then(|it| it.parent())
        .expect("an element with a parent")
}

fn test_match_angle_brackets(ctx: &MethodContext<'_>) {
    ctx.run(|fixture| {
        fixture.inline_main(&trim_indent(
            "
            type R = Result<Foo, /*comment*/ Box<[T; 92]>  b   >;

            fn foo<'a, T: Clone, K: Clone + Debug>(x: Y, y: K) {}

            fn bar<T: IntoFuture<Item=Result<(), ()>>>() {
                let x = xs.map().collect::<self::foo::Vec<_>>();
                let x = xs.map().collect::<::Vec<super::Result<&mut String, * const i32>>>();
                let x:Punctuated<Ident,Token![|]>;
            }
        ",
        ));
        let text = fixture.file_text();
        for (offset, brace) in text.char_indices() {
            if !matches!(brace, '<' | '>') {
                continue;
            }
            let parent = parent_at(fixture, offset);
            fixture
                .editor_mut()
                .move_caret_to_offset(TextSize::try_from(offset).expect("a small file"));
            let forward = brace == '<';
            let co_brace = if forward { '>' } else { '<' };
            let pair_offset = expect_hook(fixture.hooks().matched_brace_offset(
                fixture.db(),
                fixture.editor(),
                forward,
            ))
            .unwrap_or_else(|| panic!("Failed to find a pair for `{brace}` in `{parent}`"));
            let pair_offset = usize::from(pair_offset);
            assert!(text[pair_offset..].starts_with(co_brace));
            let pair_parent = parent_at(fixture, pair_offset);
            assert!(
                parent == pair_parent,
                "parent of `{brace}` is\n{parent}\nParent of `{co_brace}` is\n{pair_parent}"
            );
        }
    });
}
