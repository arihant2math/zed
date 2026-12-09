//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/macros/decl/RsMacroExpansionTest.kt

use rover_syntax::generated::SyntaxKind;
use rover_syntax::token_set::TokenSet;
use rover_syntax::token_type::RS_KEYWORDS;
use rover_test_harness::json_runner::{Arg, CorpusRunner, MethodContext};
use rover_test_harness::register_ported;

/// The texts of the keyword tokens of `set`, then `true` and `false`.
fn keywords(set: TokenSet) -> Vec<&'static str> {
    set.iter()
        .filter_map(SyntaxKind::from_raw)
        .map(SyntaxKind::debug_name)
        .chain(["true", "false"])
        .collect()
}

fn do_test(ctx: &MethodContext<'_>, code: String, expansions: impl Iterator<Item = String>) {
    let args = std::iter::once(Arg::string(code))
        .chain(expansions.map(Arg::string))
        .collect();
    ctx.call("doTest", args);
}

fn test_any_rust_keyword_may_be_matched_as_an_identifier(ctx: &MethodContext<'_>) {
    let keywords = keywords(RS_KEYWORDS);
    let calls = keywords
        .iter()
        .map(|it| format!("foo! {{ {it} }}"))
        .collect::<Vec<_>>()
        .join("\n");
    let code = format!(
        "
            macro_rules! foo {{
                ($ i:ident) => (
                    bar! {{ $ i }}
                )
            }}
            {calls}
        "
    );
    do_test(
        ctx,
        code,
        keywords.iter().map(|it| format!("bar! {{ {it} }}")),
    );
}

fn test_any_rust_keyword_may_be_used_as_a_metavar_name(ctx: &MethodContext<'_>) {
    let keywords = keywords(RS_KEYWORDS.difference(TokenSet::new(&[SyntaxKind::CRATE.raw()])));
    let code = keywords
        .iter()
        .map(|it| {
            format!(
                "
            macro_rules! {it}1 {{
                ($ {it}:ident) => (
                    use $ {it};
                )
            }}
            {it}1! {{ bar }}
        "
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    do_test(ctx, code, keywords.iter().map(|_| "use bar;".to_owned()));
}

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(
        runner,
        "RsMacroExpansionTest",
        [
            test_any_rust_keyword_may_be_matched_as_an_identifier,
            test_any_rust_keyword_may_be_used_as_a_metavar_name
        ]
    );
}
