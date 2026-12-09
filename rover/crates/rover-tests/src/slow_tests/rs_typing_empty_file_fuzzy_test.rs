//! Ported from intellij-rust: src/test/kotlin/org/rustSlowTests/RsTypingEmptyFileFuzzyTest.kt

use std::panic::{self, AssertUnwindSafe};

use super::PortedTest;
use rover_test_harness::fixture::RsTestBase;
use rover_test_harness::harness::RsTypingTestBase;

pub const TESTS: &[PortedTest] = &[PortedTest {
    class: "RsTypingEmptyFileFuzzyTest",
    method: "test fuzzy",
    run: fuzzy,
}];

fn fuzzy(base: &RsTestBase) {
    let typing = RsTypingTestBase::new().with_config(base.config().clone());
    let do_test = |c: char, before: &str, after: &str| typing.do_test_by_text(before, after, c);
    // These chars cause problems or require special treating
    let blacklist = ['\u{8}', '\t', '\r', '"', '(', '[', '{'];
    let chars = (0..=128u32)
        .filter_map(char::from_u32)
        .filter(|it| !blacklist.contains(it));
    for ch in chars {
        let mut backspace = false;
        let result = panic::catch_unwind(AssertUnwindSafe(|| {
            do_test(ch, "<caret>", &format!("{ch}<caret>"));
            backspace = true;
            do_test('\u{8}', &format!("{ch}<caret>"), "<caret>");
        }));
        if let Err(payload) = result {
            eprint!("Fuzzy test failed for character '{}'", ch.escape_default());
            if backspace {
                eprint!(" when performing backspace");
            }
            eprintln!("!");
            panic::resume_unwind(payload);
        }
    }
}
