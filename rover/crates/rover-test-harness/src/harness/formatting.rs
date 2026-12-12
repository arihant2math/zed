//! The formatter test base.

use crate::fixture::RsTestBase;
use crate::golden::{GoldenDir, dirs};
use crate::hooks::expect_hook;
use crate::util::trim_indent;

test_base!(
    /// `RsFormatterTestBase`.
    RsFormatterTestBase {}
);

impl Default for RsFormatterTestBase {
    fn default() -> Self {
        RsFormatterTestBase::new()
    }
}

impl RsFormatterTestBase {
    pub fn new() -> RsFormatterTestBase {
        RsFormatterTestBase {
            base: RsTestBase::new(),
        }
    }

    /// `doTextTest(before, after)`: reformats the whole file.
    #[track_caller]
    pub fn do_text_test(&self, before: &str, after: &str) {
        self.base.run(|fixture| {
            fixture.inline_main(&trim_indent(before));
            let hooks = fixture.hooks().clone();
            fixture.with_editor(|db, editor| expect_hook(hooks.reformat(db, editor, None)));
            fixture.check_result(&trim_indent(after));
        });
    }

    /// `checkNotChanged(text)`.
    #[track_caller]
    pub fn check_not_changed(&self, text: &str) {
        self.do_text_test(text, text);
    }

    /// `doTest()` with the golden files `<name>.rs` and `<name>_after.rs`.
    #[track_caller]
    pub fn do_test(&self, test_name: &str) {
        self.do_test_in(dirs::FORMATTER, test_name);
    }

    /// `doTest()` with the golden files of the base path `base_path`, `getBasePath()`.
    #[track_caller]
    pub fn do_test_in(&self, base_path: &str, test_name: &str) {
        let case = GoldenDir::new(base_path).case(test_name);
        let before = case.load("rs");
        let after_case = GoldenDir::at(case.path("rs").parent().expect("a fixture directory"))
            .case(&format!("{}_after", case.name()));
        let after = after_case.load("rs");
        self.do_text_test(&before, &after);
    }
}
