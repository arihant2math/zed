//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/psi/RsLiteralOffsetsTest.kt
//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/psi/LiteralOffsetsTestBase.kt

use rover_syntax::generated::SyntaxKind::{self, FLOAT_LITERAL as FLT, INTEGER_LITERAL as INT};
use rover_syntax::literal::{LiteralOffsets, offsets_for_number};
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::register_ported;

type Constructor = fn(SyntaxKind, &str) -> LiteralOffsets;

const NUMERIC_DATA: &[(SyntaxKind, &str)] = &[
    (INT, "||123||i32"),
    (INT, "||0||u"),
    (INT, "||0||"),
    (FLT, "||-12||f32"),
    (FLT, "||-12.124||f32"),
    (FLT, "||1.0e10||"),
    (FLT, "||1.0e||"),
    (FLT, "||1.0e||e"),
    (INT, "||0xABC||"),
    (INT, "||0xABC||i64"),
    (FLT, "||2.||"),
    (INT, "||0x||"),
    (INT, "||1_______||"),
    (INT, "||1_______||i32"),
];

fn number_offsets(_: SyntaxKind, text: &str) -> LiteralOffsets {
    offsets_for_number(text)
}

fn do_test(constructor: Constructor, data: &[(SyntaxKind, &str)]) {
    for (index, &(kind, text)) in data.iter().enumerate() {
        let offsets = constructor(kind, &text.replace('|', ""));
        assert_eq!(make_offsets(text), offsets, "{index}: {text}");
    }
}

fn make_offsets(text: &str) -> LiteralOffsets {
    let parts: Vec<&str> = text.split('|').collect();
    assert_eq!(parts.len(), 5, "`{text}` must have five parts");
    let prefix_end = parts[0].len();
    let open_delim_end = prefix_end + parts[1].len();
    let value_end = open_delim_end + parts[2].len();
    let close_delim_end = value_end + parts[3].len();
    let suffix_end = close_delim_end + parts[4].len();
    LiteralOffsets::from_end_offsets(
        prefix_end,
        open_delim_end,
        value_end,
        close_delim_end,
        suffix_end,
    )
}

fn test(_: &MethodContext<'_>) {
    do_test(number_offsets, NUMERIC_DATA);
}

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(runner, "RsNumericLiteralOffsetsTest", [test]);
}

#[cfg(test)]
mod tests {
    use rover_syntax::generated::SyntaxKind::{
        self, BYTE_LITERAL as BCH, CHAR_LITERAL as CHR, RAW_BYTE_STRING_LITERAL as BRW,
        RAW_STRING_LITERAL as RAW,
    };
    use rover_syntax::literal::offsets_for_text;

    use super::do_test;

    const STRING_DATA: &[(SyntaxKind, &str)] = &[
        (CHR, "|'|a|'|suf"),
        (BCH, "b|'|a|'|"),
        (BCH, "b|'|a|'|suf"),
        (CHR, "|'|a||"),
        (CHR, "|'||'|"),
        (CHR, "|'|\\\\|'|"),
        (CHR, "|'|\\'||"),
        (CHR, "|'||'|a"),
        (CHR, "|'|\\\\|'|a"),
        (CHR, "|'|\\'a||"),
        (CHR, "|'|\\\\\\'a||"),
    ];

    const RAW_STRING_DATA: &[(SyntaxKind, &str)] = &[
        (RAW, "r|\"|a|\"|suf"),
        (BRW, "br|\"|a|\"|suf"),
        (RAW, "r|\"|a|\"|"),
        (RAW, "r|###\"|aaa||"),
        (RAW, "r|###\"|aaa\"##||"),
        (RAW, "r|###\"||\"###|"),
        (RAW, "r|###\"|a\"##a|\"###|s"),
    ];

    #[test]
    fn string_literal_offsets() {
        do_test(offsets_for_text, STRING_DATA);
    }

    #[test]
    fn raw_string_literal_offsets() {
        do_test(offsets_for_text, RAW_STRING_DATA);
    }
}
