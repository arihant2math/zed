//! Inlay hint, parameter hint, code vision and parameter info test bases.

use rover_base::text::TextSize;
use rover_ide::framework::InlayHintKind;

use crate::fixture::{RsTestBase, TestFixture};
use crate::hooks::{HookResult, ParameterInfoHandlerKind, expect_hook};
use crate::markers::{
    HintMarker, InlayDumpEntry, InlayDumpStyle, dump_inlays, extract_carets, extract_hints,
    remove_inlays, render_hints,
};
use crate::test_wrapping::TestWrapping;
use crate::util::{assert_same_lines, trim_indent};

test_base!(
    /// `RsInlayTypeHintsTestBase` and the other inlay hint test bases: `<hint text="..."/>`
    /// (or `/*hint text="..."*/`) markers.
    RsInlayHintsTestBase {
        kind: InlayHintKind
    }
);

impl RsInlayHintsTestBase {
    pub fn new(kind: InlayHintKind) -> RsInlayHintsTestBase {
        RsInlayHintsTestBase {
            base: RsTestBase::new(),
            kind,
        }
    }

    /// `checkByText(code)`.
    #[track_caller]
    pub fn check_by_text(&self, code: &str) {
        self.check_hints(code, |fixture| {
            fixture
                .hooks()
                .inlay_hints(fixture.db(), fixture.file_id(), self.kind)
        });
    }

    /// `RsChainMethodTypeHintsProviderTest.doTest(code, showSameConsecutiveTypes)`:
    /// `checkByText(code)` with the chain method hints provider configured.
    #[track_caller]
    pub fn check_chain_method_hints(&self, code: &str, show_same_consecutive_types: bool) {
        self.check_hints(code, |fixture| {
            fixture.hooks().chain_method_hints(
                fixture.db(),
                fixture.file_id(),
                show_same_consecutive_types,
            )
        });
    }

    #[track_caller]
    fn check_hints(
        &self,
        code: &str,
        hints: impl Fn(&mut TestFixture) -> HookResult<Vec<HintMarker>>,
    ) {
        let hint_comment = regex::Regex::new(r"/\*(hint.*?)\*/").expect("invariant: a valid regex");
        let markup = hint_comment
            .replace_all(&trim_indent(code), "<$1/>")
            .into_owned();
        let (text, _) = extract_hints(&markup);
        self.base.run(|fixture| {
            fixture.inline_main(&text);
            let hints = expect_hook(hints(fixture));
            let actual = render_hints(&fixture.file_text(), &hints);
            let (expected_text, expected_hints) = extract_hints(&markup);
            let expected = render_hints(&extract_carets(&expected_text).text, &expected_hints);
            assert_same_lines(&expected, &actual);
        });
    }
}

test_base!(
    /// `RsInlayParameterHintsProviderTest`: parameter name hints written as `/*hint text="..."*/`
    /// inside `fn main`.
    RsInlayParameterHintsTestBase {}
);

impl Default for RsInlayParameterHintsTestBase {
    fn default() -> Self {
        RsInlayParameterHintsTestBase::new()
    }
}

impl RsInlayParameterHintsTestBase {
    pub fn new() -> RsInlayParameterHintsTestBase {
        RsInlayParameterHintsTestBase {
            base: RsTestBase::new(),
        }
    }

    /// `checkByText(code, smart)`: checks the hints of `code` as is and with `fn main` under the
    /// `#[test_proc_macros::attr_as_is]` attribute macro.
    #[track_caller]
    pub fn check_by_text(&self, code: &str, smart: bool) {
        assert!(
            code.contains("fn main() {"),
            "Please use hints inside `fn main` function - needed for testing with attr macros"
        );
        let hint_comment = regex::Regex::new(r"/\*(hint.*?)\*/").expect("invariant: a valid regex");
        let markups = [
            code.to_owned(),
            code.replace("fn main() {", "#[test_proc_macros::attr_as_is] fn main() {"),
        ]
        .map(|code| {
            hint_comment
                .replace_all(&trim_indent(&code), "<$1/>")
                .into_owned()
        });
        self.base.run(|fixture| {
            for markup in &markups {
                let (text, expected_hints) = extract_hints(markup);
                fixture.inline_main(&text);
                let hints = expect_hook(fixture.hooks().parameter_hints(
                    fixture.db(),
                    fixture.file_id(),
                    smart,
                ));
                let actual = render_hints(&fixture.file_text(), &hints);
                let expected = render_hints(&extract_carets(&text).text, &expected_hints);
                assert_same_lines(&expected, &actual);
            }
        });
    }
}

/// The id and group id of `VcsCodeVisionProvider`.
pub const VCS_CODE_VISION_PROVIDER_ID: &str = "vcs.code.vision";

test_base!(
    /// `CodeVisionTestCase`: the code vision entries of a file dumped by `InlayDumpUtil` as block
    /// inlays above the lines of their elements.
    CodeVisionTestCase { slow_usages: bool }
);

impl Default for CodeVisionTestCase {
    fn default() -> Self {
        CodeVisionTestCase::new()
    }
}

impl CodeVisionTestCase {
    pub fn new() -> CodeVisionTestCase {
        CodeVisionTestCase {
            base: RsTestBase::new().test_wrapping(TestWrapping::None),
            slow_usages: false,
        }
    }

    /// Sets the `org.rust.code.vision.usage.slow` registry value.
    pub fn slow_usages(mut self, enabled: bool) -> CodeVisionTestCase {
        self.slow_usages = enabled;
        self
    }

    /// `testProviders(expectedText, fileName, *enabledProviderGroupIds)`: configures `file_name`
    /// with the text of `expected_text` without its inlays and checks the dump of the code vision
    /// entries against it. The Rust providers are on unless the `VcsCodeVisionProvider` group is
    /// the only enabled one (`RsImplementationsCodeVisionTest` enables `rust.inheritors` alone and
    /// expects usages too); the `VcsCodeVisionProvider` has no annotation in tests and only gives
    /// entries, with its preview author info, when its group is enabled. The entries of a line
    /// form one block inlay rendered as `[first   second]`.
    #[track_caller]
    pub fn test_providers(
        &self,
        expected_text: &str,
        file_name: &str,
        enabled_provider_group_ids: &[&str],
    ) {
        let style = InlayDumpStyle::of(expected_text);
        let source = remove_inlays(expected_text, style);
        self.base.run(|fixture| {
            let file = fixture.configure_by_text_named(file_name, &source);
            let mut lenses = Vec::new();
            if enabled_provider_group_ids
                .iter()
                .any(|&it| it != VCS_CODE_VISION_PROVIDER_ID)
            {
                lenses = expect_hook(fixture.hooks().code_vision(
                    fixture.db(),
                    file,
                    self.slow_usages,
                ));
            }
            if enabled_provider_group_ids.contains(&VCS_CODE_VISION_PROVIDER_ID) {
                lenses.extend(expect_hook(
                    fixture.hooks().vcs_code_vision(fixture.db(), file),
                ));
            }
            let text = fixture.file_text();
            let mut lines: Vec<(TextSize, Vec<String>)> = Vec::new();
            for lens in lenses {
                let start = usize::from(lens.range.start());
                let line_start =
                    TextSize::from(text[..start].rfind('\n').map_or(0, |it| it + 1) as u32);
                match lines.iter_mut().find(|(offset, _)| *offset == line_start) {
                    Some((_, entries)) => entries.push(lens.text),
                    None => lines.push((line_start, vec![lens.text])),
                }
            }
            let inlays: Vec<InlayDumpEntry> = lines
                .into_iter()
                .map(|(offset, entries)| InlayDumpEntry {
                    offset,
                    block: true,
                    content: format!("[{}]", entries.join("   ")),
                })
                .collect();
            assert_same_lines(expected_text, &dump_inlays(&text, &inlays, style));
        });
    }
}

test_base!(
    /// `RsParameterInfoHandlerTestBase`: the parameter info shown at the caret.
    RsParameterInfoHandlerTestBase {
        handler: ParameterInfoHandlerKind
    }
);

impl RsParameterInfoHandlerTestBase {
    pub fn new(handler: ParameterInfoHandlerKind) -> RsParameterInfoHandlerTestBase {
        RsParameterInfoHandlerTestBase {
            base: RsTestBase::new(),
            handler,
        }
    }

    /// `checkByText(code, *hintWithIndex)`: the rendered items of the parameter info at the
    /// caret with the current parameter index (`-1` for none); an empty list or an empty first
    /// hint expects no parameter info.
    #[track_caller]
    pub fn check_by_text(&self, code: &str, hint_with_index: &[(&str, i64)]) {
        self.base.run(|fixture| {
            fixture.configure_by_text_named("main.rs", code);
            let info = expect_hook(fixture.hooks().parameter_info(
                fixture.db(),
                fixture.editor(),
                self.handler,
            ));
            if hint_with_index
                .first()
                .is_some_and(|(hint, _)| !hint.is_empty())
            {
                let info = info.expect("Hint not found");
                assert!(!info.items.is_empty(), "Parameters are empty");
                assert_eq!(hint_with_index.len(), info.items.len());
                let index = info.current_parameter.map_or(-1, |it| {
                    i64::try_from(it).expect("invariant: a small index")
                });
                for ((hint, expected_index), item) in hint_with_index.iter().zip(&info.items) {
                    assert_eq!(*hint, item.text);
                    assert_eq!(*expected_index, index);
                }
            } else if info.is_some() {
                panic!("Unexpected hint found");
            }
        });
    }
}
