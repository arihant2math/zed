//! The driver of the lexer and parser tests checked against golden files.

use rover_syntax::generated::SyntaxKind;
use rover_syntax::lexer::{ESCAPABLE_LITERALS_TOKEN_SET, RsEscapesLexer};

use crate::golden::dirs;
use crate::harness::{MirBuildTestBase, RsLexerTestBase, RsParsingTestBase};
use crate::json_runner::{Arg, DriverContext, Unsupported};

/// The escapable literal kind named `name`, e.g. `BYTE_STRING_LITERAL`.
fn escapable_literal_kind(name: &str) -> Option<SyntaxKind> {
    ESCAPABLE_LITERALS_TOKEN_SET
        .iter()
        .filter_map(SyntaxKind::from_raw)
        .find(|kind| kind.debug_name() == name)
}

pub(super) fn golden_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let name = ctx.method.name.as_str();
    let class_is = |class: &str| ctx.file.class_chain().any(|it| it == class);
    if class_is("RsParsingTestCaseBase") {
        let data_path = ctx
            .file
            .base_class_strings()
            .first()
            .copied()
            .ok_or_else(|| {
                Unsupported::new("parser fixture directory is not a constructor argument")
            })?;
        let base = RsParsingTestBase::new(data_path);
        if ctx.call.callee == "checkFileParsed" {
            base.check_file_parsed(name);
            return Ok(());
        }
        let check_result = ctx
            .call
            .positional()
            .first()
            .and_then(|it| it.as_bool())
            .unwrap_or(true);
        if check_result {
            let has_errors = base.do_test(name);
            match data_path {
                "complete" if ctx.file.class == "RsCompleteParsingTestCase" => {
                    assert!(!has_errors, "unexpected parse errors in {name}")
                }
                "partial" => assert!(has_errors, "expected parse errors in {name}"),
                _ => {}
            }
        } else {
            base.check_file_parsed(name);
        }
        return Ok(());
    }
    if ctx.file.class == "RsLexingTestCase" {
        RsLexerTestBase::default().do_test(name);
        return Ok(());
    }
    if ctx.file.class == "RsHighlightingLexingTestCase" {
        RsLexerTestBase::new(dirs::LEXER_HIGHLIGHTING).do_highlighting_test(name);
        return Ok(());
    }
    if ctx.file.class == "RsEscapesLexerTestCase" {
        let lexer = match ctx.call.positional().first() {
            None => RsEscapesLexer::of(SyntaxKind::STRING_LITERAL),
            Some(Arg::Call { callee, args }) if callee == "RsEscapesLexer.of" => args
                .first()
                .and_then(Arg::symbol_name)
                .and_then(escapable_literal_kind)
                .and_then(RsEscapesLexer::of),
            Some(_) => None,
        }
        .ok_or_else(|| Unsupported::new("unsupported escapes lexer argument"))?;
        RsLexerTestBase::new(dirs::LEXER_ESCAPES).do_escapes_test(name, lexer);
        return Ok(());
    }
    if ctx.file.class == "MirBuildTest" {
        MirBuildTestBase::new()
            .with_config(ctx.config.clone())
            .named(name)
            .do_test(name);
        return Ok(());
    }
    Err(Unsupported::new(format!(
        "no golden driver for `{}.{}`",
        ctx.file.class, ctx.call.callee
    )))
}
