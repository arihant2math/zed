//! Ported from intellij-rust: src/test/kotlin/org/rustSlowTests/RsTypingEmptyFileFuzzyTest.kt

use std::panic::{self, AssertUnwindSafe};

use super::PortedTest;
use rover_test_harness::fixture::RsTestBase;
use rover_test_harness::harness::check_by_text;
use rover_test_harness::hooks::expect_hook;

pub const TESTS: &[PortedTest] = &[PortedTest {
    class: "RsTypingEmptyFileFuzzyTest",
    method: "test fuzzy",
    run: fuzzy,
}];

/// `checkByText(before, after) { myFixture.type(c) }`.
fn do_test(base: &RsTestBase, c: char, before: &str, after: &str) {
    base.run(|fixture| {
        check_by_text(fixture, before, after, "main.rs", |fixture| {
            let hooks = fixture.hooks().clone();
            fixture.with_editor(|db, editor| {
                expect_hook(hooks.type_text(db, editor, c.encode_utf8(&mut [0; 4])))
            });
        });
    });
}

fn fuzzy(base: &RsTestBase) {
    let do_test = |c: char, before: &str, after: &str| do_test(base, c, before, after);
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
