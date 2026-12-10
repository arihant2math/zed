//! `CodeInsightTestFixture.testRainbow`: rainbow highlighting rendered as `<rainbow>` tags.

use std::cmp::Reverse;
use std::sync::LazyLock;

use regex::Regex;
use rover_base::text::TextSize;

use crate::fixture::{RsTestBase, TestFixture};
use crate::hooks::{RainbowHighlight, expect_hook};

const RAINBOW: &str = "rainbow";

/// The colors of `RainbowHighlighter` in unit test mode, `#000001,#000002,#000003,#000004`.
const UNIT_TEST_COLORS: [u32; 4] = [0x000001, 0x000002, 0x000003, 0x000004];

static RAINBOW_OPEN_TAG: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"<rainbow(\scolor='[^']*')?>").expect("valid regex"));

/// `RsRainbowVisitorTest`.
#[derive(Debug, Clone)]
pub struct RsRainbowVisitorTestBase {
    pub base: RsTestBase,
}

impl Default for RsRainbowVisitorTestBase {
    fn default() -> Self {
        RsRainbowVisitorTestBase::new()
    }
}

impl RsRainbowVisitorTestBase {
    pub fn new() -> RsRainbowVisitorTestBase {
        RsRainbowVisitorTestBase {
            base: RsTestBase::new(),
        }
    }

    pub fn with_base(base: RsTestBase) -> RsRainbowVisitorTestBase {
        RsRainbowVisitorTestBase { base }
    }

    /// `checkRainbow(code, isRainbowOn, withColor)`.
    #[track_caller]
    pub fn check_rainbow(&self, code: &str, is_rainbow_on: bool, with_color: bool) {
        self.base
            .run(|fixture| fixture.test_rainbow("main.rs", code, is_rainbow_on, with_color));
    }
}

impl TestFixture {
    /// `myFixture.testRainbow(fileName, text, isRainbowOn, withColor)`: configures `text`
    /// without its `<rainbow>` tags and checks that the rainbow highlights, with their colors
    /// when `with_color`, put them back. Rainbow visitors do not run when rainbow highlighting
    /// is off.
    #[track_caller]
    pub fn test_rainbow(
        &mut self,
        file_name: &str,
        text: &str,
        is_rainbow_on: bool,
        with_color: bool,
    ) {
        let stripped = RAINBOW_OPEN_TAG
            .replace_all(text, "")
            .replace(&format!("</{RAINBOW}>"), "");
        let file = self.configure_by_text_named(file_name, &stripped);
        let highlights = if is_rainbow_on {
            expect_hook(
                self.hooks()
                    .rainbow_highlighting(self.db(), file, UNIT_TEST_COLORS.len()),
            )
        } else {
            Vec::new()
        };
        let actual = tags_from_highlights(&self.file_text(), &highlights, with_color);
        assert_eq!(text, actual, "rainbow highlighting differs");
    }
}

/// `CodeInsightTestFixtureImpl.getTagsFromSegments` for rainbow highlights: `text` with every
/// highlight wrapped in a `<rainbow>` tag, with a `color='AARRGGBB'` attribute when
/// `with_color`.
fn tags_from_highlights(text: &str, highlights: &[RainbowHighlight], with_color: bool) -> String {
    let mut borders: Vec<(TextSize, bool, String)> = Vec::with_capacity(highlights.len() * 2);
    for highlight in highlights {
        let open = if with_color {
            let rgb = UNIT_TEST_COLORS[highlight.color_index % UNIT_TEST_COLORS.len()];
            format!("<{RAINBOW} color='{:x}'>", 0xff00_0000 | rgb)
        } else {
            format!("<{RAINBOW}>")
        };
        borders.push((highlight.range.start(), true, open));
        borders.push((highlight.range.end(), false, format!("</{RAINBOW}>")));
    }
    borders.sort_by_key(|(offset, open, _)| (Reverse(*offset), !open));
    let mut result = text.to_owned();
    for (offset, _, tag) in borders {
        result.insert_str(usize::from(offset), &tag);
    }
    result
}

#[cfg(test)]
mod tests {
    use rover_base::text::TextRange;

    use super::*;

    fn highlight(start: u32, end: u32, color_index: usize) -> RainbowHighlight {
        RainbowHighlight {
            range: TextRange::new(start.into(), end.into()),
            color_index,
        }
    }

    #[test]
    fn tags() {
        let text = "let ab = cd;";
        let highlights = [highlight(9, 11, 0), highlight(4, 6, 3)];
        assert_eq!(
            tags_from_highlights(text, &highlights, false),
            "let <rainbow>ab</rainbow> = <rainbow>cd</rainbow>;"
        );
        assert_eq!(
            tags_from_highlights(text, &highlights, true),
            "let <rainbow color='ff000004'>ab</rainbow> = <rainbow color='ff000001'>cd</rainbow>;"
        );
    }

    #[test]
    fn adjacent_tags() {
        let highlights = [highlight(0, 1, 1), highlight(1, 2, 1)];
        assert_eq!(
            tags_from_highlights("ab", &highlights, false),
            "<rainbow>a</rainbow><rainbow>b</rainbow>"
        );
    }

    #[test]
    fn strips_tags() {
        assert_eq!(
            RAINBOW_OPEN_TAG.replace_all("<rainbow color='ff000002'>a</rainbow> <rainbow>b", ""),
            "a</rainbow> b"
        );
    }
}
