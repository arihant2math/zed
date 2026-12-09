//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/utils/RsEscapesUtilsTest.kt

use rover_syntax::escapes::unescape_rust;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::register_ported;

/// `(input, expected, unicode, eol, extendedByte)`.
const DATA: &[(&str, &str, bool, bool, bool)] = &[
    ("aaa", "aaa", true, true, false),
    ("aaa", "aaa", false, false, false),
    ("a\\na", "a\na", true, true, false),
    ("a\\ra", "a\ra", true, true, false),
    ("a\\ta", "a\ta", true, true, false),
    ("a\\0a", "a\u{0}a", true, true, false),
    ("a\\'a", "a'a", true, true, false),
    ("a\\\"a", "a\"a", true, true, false),
    ("a\\\\a", "a\\a", true, true, false),
    ("a\\x20a", "a a", true, true, false),
    ("a\\x0aa", "a\na", true, true, false),
    ("a\\x0Aa", "a\na", true, true, false),
    ("foo\\\n    bar", "foobar", true, true, false),
    ("foo\\\r\n    bar", "foobar", true, true, false),
    ("foo\\\r\n    bar", "foo\\\r\n    bar", true, false, false),
    ("foo\\r\\nbar", "foo\r\nbar", true, true, false),
    (
        "\\u{0119}dw\\u{0105}rd",
        "\u{0119}dw\u{0105}rd",
        true,
        true,
        false,
    ),
    (
        "\\u{0119}dw\\u{0105}rd",
        "\\u{0119}dw\\u{0105}rd",
        false,
        true,
        false,
    ),
    ("\\u{0}", "\u{0}", true, true, false),
    ("\\u{00}", "\u{0}", true, true, false),
    ("\\u{000}", "\u{0}", true, true, false),
    ("\\u{0000}", "\u{0}", true, true, false),
    ("\\u{00000}", "\u{0}", true, true, false),
    ("\\u{000000}", "\u{0}", true, true, false),
    ("\\u{0000000}", "\\u{0000000}", true, true, false),
    ("\\u{00000000}", "\\u{00000000}", true, true, false),
    ("\\u{_0}", "\\u{_0}", true, true, false),
    ("\\u{0_0}", "\u{0}", true, true, false),
    ("\\u{0___0___0}", "\u{0}", true, true, false),
    ("\\u{}", "\\u{}", true, true, false),
    ("\\u{", "\\u{", true, true, false),
    ("\\u", "\\u", true, true, false),
    ("\\u{zzzz}", "\\u{zzzz}", true, true, false),
    ("\\xff", "\\xff", true, true, false),
    ("\\xff", "\u{ff}", true, true, true),
];

fn test(_: &MethodContext<'_>) {
    for (index, &(input, expected, unicode, eol, extended_byte)) in DATA.iter().enumerate() {
        assert_eq!(
            expected,
            unescape_rust(input, unicode, eol, extended_byte),
            "{index}: \"{input}\" → \"{expected}\" U:{unicode} E:{eol}"
        );
    }
}

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(runner, "UnescapeRsTest", [test]);
}
