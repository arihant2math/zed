//! Inline test markers: carets and selections, `//^` and `//X` element markers, XML
//! highlighting tags, inlay hint and folding markup.
//!
//! The marker offset rules are those of `findElementsWithDataAndOffsetInEditor` in
//! `common.kt`, the highlighting markup is that of IntelliJ's `ExpectedHighlightingData`.

use std::cmp::Reverse;
use std::fmt::Write as _;

use regex::Regex;
use rover_base::text::{TextRange, TextSize};
use smol_str::SmolStr;

pub const CARET_MARKER: &str = "<caret>";
pub const CARET_COMMENT_MARKER: &str = "/*caret*/";
pub const SELECTION_START_MARKER: &str = "<selection>";
pub const SELECTION_END_MARKER: &str = "</selection>";

/// `replaceCaretMarker`: `/*caret*/` becomes `<caret>`.
pub fn replace_caret_marker(text: &str) -> String {
    text.replace(CARET_COMMENT_MARKER, CARET_MARKER)
}

/// `hasCaretMarker`.
pub fn has_caret_marker(text: &str) -> bool {
    text.contains(CARET_COMMENT_MARKER) || text.contains(CARET_MARKER)
}

/// `replaceSelectionMarker`: `/*selection*/` and `/*selection**/` become XML markers.
pub fn replace_selection_marker(text: &str) -> String {
    text.replace("/*selection*/", SELECTION_START_MARKER)
        .replace("/*selection**/", SELECTION_END_MARKER)
}

/// `hasSelectionMarker`.
pub fn has_selection_marker(text: &str) -> bool {
    text.contains(SELECTION_START_MARKER) && text.contains(SELECTION_END_MARKER)
}

fn text_size(offset: usize) -> TextSize {
    TextSize::from(u32::try_from(offset).expect("test texts are smaller than 4 GiB"))
}

/// A caret with an optional selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CaretState {
    pub caret: Option<TextSize>,
    pub selection: Option<TextRange>,
}

impl CaretState {
    /// Where the caret is: its explicit position, else the end of the selection, like
    /// IntelliJ does for selections without a caret.
    pub fn offset(&self) -> Option<TextSize> {
        self.caret.or_else(|| self.selection.map(|it| it.end()))
    }
}

/// A text with its `<caret>`, `<selection>` and `</selection>` markers removed,
/// `EditorTestUtil.extractCaretAndSelectionMarkers`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaretsAndSelections {
    pub text: String,
    pub carets: Vec<CaretState>,
}

impl CaretsAndSelections {
    pub fn caret(&self) -> Option<TextSize> {
        self.carets.first().and_then(CaretState::offset)
    }

    pub fn selection(&self) -> Option<TextRange> {
        self.carets.first().and_then(|it| it.selection)
    }

    /// The text with the markers of the first caret put back, `<caret>` after `<selection>`.
    pub fn render(&self) -> String {
        render_carets(&self.text, &self.carets)
    }
}

/// Extracts `<caret>` (and `/*caret*/`), `<selection>` and `</selection>` markers.
#[track_caller]
pub fn extract_carets(text: &str) -> CaretsAndSelections {
    let text = replace_caret_marker(text);
    let markers = [CARET_MARKER, SELECTION_START_MARKER, SELECTION_END_MARKER];
    let mut clean = String::with_capacity(text.len());
    let mut carets = Vec::new();
    let mut current: Option<CaretState> = None;
    let mut selection_start: Option<TextSize> = None;
    let mut rest = text.as_str();
    loop {
        let next = markers
            .iter()
            .filter_map(|marker| rest.find(marker).map(|index| (index, *marker)))
            .min_by_key(|(index, _)| *index);
        let Some((index, marker)) = next else {
            clean.push_str(rest);
            break;
        };
        clean.push_str(&rest[..index]);
        rest = &rest[index + marker.len()..];
        let offset = text_size(clean.len());
        match marker {
            CARET_MARKER => {
                if selection_start.is_some() {
                    current.get_or_insert_with(CaretState::default).caret = Some(offset);
                } else {
                    carets.extend(current.take());
                    carets.push(CaretState {
                        caret: Some(offset),
                        selection: None,
                    });
                }
            }
            SELECTION_START_MARKER => {
                assert!(selection_start.is_none(), "nested `<selection>` markers");
                carets.extend(current.take());
                selection_start = Some(offset);
                current = Some(CaretState::default());
            }
            _ => {
                let start = selection_start
                    .take()
                    .expect("`</selection>` without `<selection>`");
                let mut state = current.take().unwrap_or_default();
                state.selection = Some(TextRange::new(start, offset));
                carets.push(state);
            }
        }
    }
    assert!(selection_start.is_none(), "unclosed `<selection>` marker");
    carets.extend(current);
    CaretsAndSelections {
        text: clean,
        carets,
    }
}

/// Inserts caret and selection markers into `text`, the inverse of [`extract_carets`].
pub fn render_carets(text: &str, carets: &[CaretState]) -> String {
    let mut inserts: Vec<(TextSize, u8, &str)> = Vec::new();
    for state in carets {
        if let Some(selection) = state.selection {
            inserts.push((selection.start(), 0, SELECTION_START_MARKER));
            inserts.push((selection.end(), 2, SELECTION_END_MARKER));
        }
        if let Some(caret) = state.caret {
            inserts.push((caret, 1, CARET_MARKER));
        }
    }
    inserts.sort_by_key(|&(offset, order, _)| (offset, order));
    let mut result = String::with_capacity(text.len() + inserts.len() * 12);
    let mut last = 0;
    for (offset, _, marker) in inserts {
        let offset = usize::from(offset);
        result.push_str(&text[last..offset]);
        result.push_str(marker);
        last = offset;
    }
    result.push_str(&text[last..]);
    result
}

/// An element marker like `//^ data` or `//X`: the marker points at the column of its last
/// character on the line above.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineMarker {
    /// The text after the marker up to the end of the line, trimmed.
    pub data: String,
    /// The offset the marker points to.
    pub offset: TextSize,
    /// The offset of the marker itself.
    pub marker_offset: TextSize,
}

/// Finds all `<comment_prefix><marker>` markers, e.g. `//^`, with the exact offset rules of
/// `findElementsWithDataAndOffsetInEditor`: the column of the last marker character, clamped
/// to the end of the previous line. Columns are counted in characters.
#[track_caller]
pub fn find_line_markers(text: &str, marker: &str, comment_prefix: &str) -> Vec<LineMarker> {
    let full_marker = format!("{comment_prefix}{marker}");
    let line_starts: Vec<usize> = std::iter::once(0)
        .chain(text.match_indices('\n').map(|(index, _)| index + 1))
        .collect();
    let line_of = |offset: usize| line_starts.partition_point(|&start| start <= offset) - 1;
    let line_end = |line: usize| {
        line_starts
            .get(line + 1)
            .map_or(text.len(), |&next| next - 1)
    };
    let mut result = Vec::new();
    for (marker_offset, _) in text.match_indices(&full_marker) {
        let after = &text[marker_offset + full_marker.len()..];
        let data = after[..after.find('\n').unwrap_or(after.len())]
            .trim()
            .to_owned();
        let last_char_offset = marker_offset + full_marker.len()
            - full_marker.chars().last().map_or(0, char::len_utf8);
        let marker_line = line_of(last_char_offset);
        assert!(
            marker_line > 0,
            "`{full_marker}` marker on the first line points nowhere:\n{text}"
        );
        let column = text[line_starts[marker_line]..last_char_offset]
            .chars()
            .count();
        let target_line_start = line_starts[marker_line - 1];
        let target_line_end = line_end(marker_line - 1);
        let target = text[target_line_start..target_line_end]
            .char_indices()
            .nth(column)
            .map_or(target_line_end, |(index, _)| target_line_start + index);
        result.push(LineMarker {
            data,
            offset: text_size(target),
            marker_offset: text_size(marker_offset),
        });
    }
    result
}

/// The single `marker` in `text`, `findElementWithDataAndOffsetInEditor`.
#[track_caller]
pub fn find_single_line_marker(text: &str, marker: &str, comment_prefix: &str) -> LineMarker {
    let mut markers = find_line_markers(text, marker, comment_prefix);
    assert!(
        !markers.is_empty(),
        "No `{comment_prefix}{marker}` marker:\n{text}"
    );
    assert!(
        markers.len() == 1,
        "More than one `{comment_prefix}{marker}` marker:\n{text}"
    );
    markers.pop().expect("invariant: one marker")
}

pub const ERROR_MARKER: &str = "error";
pub const WARNING_MARKER: &str = "warning";
pub const WEAK_WARNING_MARKER: &str = "weak_warning";
pub const INFO_MARKER: &str = "info";
pub const INJECT_MARKER: &str = "inject";
pub const SYMBOL_NAME_MARKER: &str = "symbolName";
pub const END_LINE_HIGHLIGHT_MARKER: &str = "EOLError";
pub const END_LINE_WARNING_MARKER: &str = "EOLWarning";

/// The tags of the standard severities, in the order `ExpectedHighlightingData` registers them.
pub const STANDARD_HIGHLIGHT_TAGS: &[&str] = &[
    ERROR_MARKER,
    WARNING_MARKER,
    WEAK_WARNING_MARKER,
    INFO_MARKER,
    INJECT_MARKER,
    SYMBOL_NAME_MARKER,
    END_LINE_HIGHLIGHT_MARKER,
    END_LINE_WARNING_MARKER,
];

/// A highlighted range described by an XML tag such as `<error descr="...">...</error>`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct HighlightMarker {
    pub tag: SmolStr,
    pub range: TextRange,
    /// `None` when the tag has no `descr` attribute: any description matches.
    pub description: Option<String>,
    pub type_: Option<String>,
    pub text_attributes_key: Option<String>,
    pub tooltip: Option<String>,
}

impl HighlightMarker {
    pub fn new(tag: impl Into<SmolStr>, range: TextRange, description: Option<String>) -> Self {
        HighlightMarker {
            tag: tag.into(),
            range,
            description,
            type_: None,
            text_attributes_key: None,
            tooltip: None,
        }
    }
}

/// A text with highlighting markup removed and the highlights it described.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HighlightMarkup {
    pub text: String,
    pub highlights: Vec<HighlightMarker>,
}

const ATTR_VALUE: &str = r#"((?:[^"]|\\"|\\\\"|\\\[|\\])*)"#;

fn alternation(tags: &[&str]) -> String {
    let mut tags: Vec<&str> = tags.to_vec();
    tags.sort_by_key(|it| Reverse(it.len()));
    tags.iter()
        .map(|it| regex::escape(it))
        .collect::<Vec<_>>()
        .join("|")
}

/// `<tag ...>`, `</tag>` and `<tag .../>`, the tag regex of `RsAnnotationTestFixture`.
fn highlight_tag_regex(tags: &[&str]) -> Regex {
    let pattern = format!(
        concat!(
            r"<(/)?({tags})",
            r#"(?:\s+descr="{value}")?"#,
            r#"(?:\s+type="([0-9A-Z_]+)")?"#,
            r#"(?:\s+foreground="[0-9xa-f]+")?"#,
            r#"(?:\s+background="[0-9xa-f]+")?"#,
            r#"(?:\s+effectcolor="[0-9xa-f]+")?"#,
            r#"(?:\s+effecttype="[A-Z]+")?"#,
            r#"(?:\s+fonttype="[0-9]+")?"#,
            r#"(?:\s+textAttributesKey="{value}")?"#,
            r#"(?:\s+bundleMsg="(?:[^"]|\\"|\\\\")*")?"#,
            r#"(?:\s+tooltip="((?:[^"]|\\"|\\\\")*)")?"#,
            r"\s*(/)?>",
        ),
        tags = alternation(tags),
        value = ATTR_VALUE,
    );
    Regex::new(&pattern).expect("invariant: a valid highlighting regex")
}

fn unescape_attr(value: &str) -> String {
    value.replace("\\\"", "\"")
}

fn escape_attr(value: &str) -> String {
    value.replace('"', "\\\"")
}

/// Removes the highlighting tags named in `tags` from `text`, collecting the ranges they
/// enclose. Tags must nest properly; like `ExpectedHighlightingData`, which looks for the
/// closing tag of each opening tag, a closing tag of a kind that is not open stays in the text.
#[track_caller]
pub fn parse_highlighting(text: &str, tags: &[&str]) -> HighlightMarkup {
    let regex = highlight_tag_regex(tags);
    let mut clean = String::with_capacity(text.len());
    let mut highlights = Vec::new();
    let mut open: Vec<(SmolStr, TextSize, HighlightMarker)> = Vec::new();
    let mut last = 0;
    for captures in regex.captures_iter(text) {
        let whole = captures.get(0).expect("invariant: group 0 exists");
        let name = SmolStr::new(&captures[2]);
        let is_closing = captures.get(1).is_some();
        if is_closing && !open.iter().any(|(open_name, _, _)| *open_name == name) {
            continue;
        }
        clean.push_str(&text[last..whole.start()]);
        last = whole.end();
        let offset = text_size(clean.len());
        if is_closing {
            let (open_name, start, mut marker) =
                open.pop().expect("invariant: a tag of this kind is open");
            assert!(
                open_name == name,
                "`</{name}>` closes `<{open_name}>` at {offset:?} in\n{text}"
            );
            marker.range = TextRange::new(start, offset);
            highlights.push(marker);
            continue;
        }
        let marker = HighlightMarker {
            tag: name.clone(),
            range: TextRange::empty(offset),
            description: captures.get(3).map(|it| unescape_attr(it.as_str())),
            type_: captures.get(4).map(|it| it.as_str().to_owned()),
            text_attributes_key: captures.get(5).map(|it| unescape_attr(it.as_str())),
            tooltip: captures.get(6).map(|it| unescape_attr(it.as_str())),
        };
        if captures.get(7).is_some() {
            highlights.push(marker);
        } else {
            open.push((name, offset, marker));
        }
    }
    clean.push_str(&text[last..]);
    if let Some((name, start, _)) = open.last() {
        panic!("unclosed `<{name}>` at {start:?} in\n{text}");
    }
    sort_highlights(&mut highlights);
    HighlightMarkup {
        text: clean,
        highlights,
    }
}

/// Sorts highlights outermost first: by start, then by descending end, then by tag and
/// description, so that equal sets render identically.
pub fn sort_highlights(highlights: &mut [HighlightMarker]) {
    highlights.sort_by(|a, b| {
        (
            a.range.start(),
            Reverse(a.range.end()),
            &a.tag,
            &a.description,
        )
            .cmp(&(
                b.range.start(),
                Reverse(b.range.end()),
                &b.tag,
                &b.description,
            ))
    });
}

fn open_tag(marker: &HighlightMarker) -> String {
    let mut tag = format!("<{}", marker.tag);
    if let Some(description) = &marker.description {
        let _ = write!(tag, " descr=\"{}\"", escape_attr(description));
    }
    if let Some(type_) = &marker.type_ {
        let _ = write!(tag, " type=\"{type_}\"");
    }
    if let Some(key) = &marker.text_attributes_key {
        let _ = write!(tag, " textAttributesKey=\"{}\"", escape_attr(key));
    }
    if let Some(tooltip) = &marker.tooltip {
        let _ = write!(tag, " tooltip=\"{}\"", escape_attr(tooltip));
    }
    tag.push('>');
    tag
}

/// Renders `highlights` into `text` as XML tags, the inverse of [`parse_highlighting`].
pub fn render_highlighting(text: &str, highlights: &[HighlightMarker]) -> String {
    let mut sorted = highlights.to_vec();
    sort_highlights(&mut sorted);
    // (offset, closes before opens, nesting key, tag text)
    let mut events: Vec<(TextSize, u8, i64, String)> = Vec::new();
    for (index, marker) in sorted.iter().enumerate() {
        let index = index as i64;
        events.push((marker.range.start(), 1, index, open_tag(marker)));
        events.push((marker.range.end(), 0, -index, format!("</{}>", marker.tag)));
    }
    events.sort_by_key(|(offset, order, key, _)| (*offset, *order, *key));
    let mut result = String::with_capacity(text.len() + events.len() * 16);
    let mut last = 0;
    for (offset, _, _, tag) in events {
        let offset = usize::from(offset).min(text.len());
        result.push_str(&text[last..offset]);
        result.push_str(&tag);
        last = offset;
    }
    result.push_str(&text[last..]);
    result
}

/// Which highlight tags take part in a comparison, the `checkWarn`/`checkInfo`/`checkWeakWarn`
/// flags of `CodeInsightTestFixture.checkHighlighting` plus extra registered severities.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HighlightCheck {
    pub check_warnings: bool,
    pub check_infos: bool,
    pub check_weak_warnings: bool,
    pub ignore_extra_highlighting: bool,
    pub extra_tags: Vec<SmolStr>,
}

impl Default for HighlightCheck {
    fn default() -> HighlightCheck {
        HighlightCheck {
            check_warnings: true,
            check_infos: false,
            check_weak_warnings: false,
            ignore_extra_highlighting: false,
            extra_tags: Vec::new(),
        }
    }
}

impl HighlightCheck {
    /// All tags removed from the text, enabled or not.
    pub fn all_tags(&self) -> Vec<&str> {
        STANDARD_HIGHLIGHT_TAGS
            .iter()
            .copied()
            .chain(self.extra_tags.iter().map(SmolStr::as_str))
            .collect()
    }

    pub fn is_enabled(&self, tag: &str) -> bool {
        match tag {
            WARNING_MARKER | END_LINE_WARNING_MARKER => self.check_warnings,
            WEAK_WARNING_MARKER => self.check_weak_warnings,
            INFO_MARKER | INJECT_MARKER => self.check_infos,
            _ => true,
        }
    }

    /// Compares `actual` with the markup of `expected_markup` and returns both rendered in
    /// canonical form, `(expected, actual)`. Disabled severities are ignored on both sides;
    /// expected tags without `descr` match any description. Like the containment check of
    /// `ExpectedHighlightingData`, an actual highlight is matched with an expected one of the
    /// same description when there is one.
    pub fn compare(
        &self,
        expected_markup: &HighlightMarkup,
        actual: &[HighlightMarker],
    ) -> (String, String) {
        let expected: Vec<HighlightMarker> = expected_markup
            .highlights
            .iter()
            .filter(|it| self.is_enabled(&it.tag))
            .cloned()
            .collect();
        let mut actual: Vec<HighlightMarker> = actual
            .iter()
            .filter(|it| self.is_enabled(&it.tag))
            .cloned()
            .collect();
        let same_place =
            |a: &HighlightMarker, e: &HighlightMarker| a.range == e.range && a.tag == e.tag;
        if self.ignore_extra_highlighting {
            actual.retain(|a| expected.iter().any(|e| same_place(a, e)));
        }
        for marker in &mut actual {
            let mut candidates = expected.iter().filter(|e| same_place(marker, e));
            let exact = candidates
                .clone()
                .find(|e| e.description == marker.description);
            if let Some(expected) = exact.or_else(|| candidates.next()) {
                if expected.description.is_none() {
                    marker.description = None;
                }
                if expected.type_.is_none() {
                    marker.type_ = None;
                }
                if expected.text_attributes_key.is_none() {
                    marker.text_attributes_key = None;
                }
                if expected.tooltip.is_none() {
                    marker.tooltip = None;
                }
            }
        }
        let mut expected = expected;
        dedup_highlights(&mut expected);
        dedup_highlights(&mut actual);
        (
            render_highlighting(&expected_markup.text, &expected),
            render_highlighting(&expected_markup.text, &actual),
        )
    }

    /// Asserts that `actual` matches `expected_markup`.
    #[track_caller]
    pub fn assert_matches(&self, expected_markup: &HighlightMarkup, actual: &[HighlightMarker]) {
        let (expected, actual) = self.compare(expected_markup, actual);
        assert!(
            expected == actual,
            "highlighting differs\n--- expected\n{expected}\n--- actual\n{actual}\n---"
        );
    }
}

/// Removes repeated highlights: `ExpectedHighlightingData` matches actual and expected
/// highlights as sets.
fn dedup_highlights(highlights: &mut Vec<HighlightMarker>) {
    let mut seen = std::collections::HashSet::new();
    highlights.retain(|it| seen.insert(it.clone()));
}

fn comment_tag_regex(tags: &[&str]) -> Regex {
    Regex::new(&format!(r"/\*((?:{}).*?)(\*)?\*/", alternation(tags)))
        .expect("invariant: a valid comment tag regex")
}

/// `replaceHighlightingCommentsWithXmlTags`: `/*error descr="x"*/` becomes `<error descr="x">`
/// and `/*error**/` becomes `</error>`.
pub fn replace_highlighting_comments_with_xml_tags(text: &str, tags: &[&str]) -> String {
    comment_tag_regex(tags)
        .replace_all(text, |captures: &regex::Captures<'_>| {
            let body = &captures[1];
            if captures.get(2).is_some() {
                format!("</{body}>")
            } else {
                format!("<{body}>")
            }
        })
        .into_owned()
}

/// `replaceHighlightingXmlTagsWithRustComments`, the inverse of
/// [`replace_highlighting_comments_with_xml_tags`].
pub fn replace_highlighting_xml_tags_with_rust_comments(text: &str, tags: &[&str]) -> String {
    let regex = highlight_tag_regex(tags);
    regex
        .replace_all(text, |captures: &regex::Captures<'_>| {
            let whole = &captures[0];
            if captures.get(1).is_some() {
                format!("/*{}**/", &captures[2])
            } else {
                let inner = whole[1..whole.len() - 1].trim_end_matches('/').trim_end();
                format!("/*{inner}*/")
            }
        })
        .into_owned()
}

/// An inlay hint written as `<hint text="..."/>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HintMarker {
    pub offset: TextSize,
    pub text: String,
}

fn hint_regex() -> Regex {
    Regex::new(r#"<hint\s+text="((?:[^"\\]|\\.)*)"\s*/>"#).expect("invariant: a valid hint regex")
}

/// Removes `<hint text="..."/>` markers, `InlayHintsChecker.extractInlaysAndCaretInfo`.
pub fn extract_hints(text: &str) -> (String, Vec<HintMarker>) {
    let mut clean = String::with_capacity(text.len());
    let mut hints = Vec::new();
    let mut last = 0;
    for captures in hint_regex().captures_iter(text) {
        let whole = captures.get(0).expect("invariant: group 0 exists");
        clean.push_str(&text[last..whole.start()]);
        last = whole.end();
        hints.push(HintMarker {
            offset: text_size(clean.len()),
            text: unescape_attr(&captures[1]),
        });
    }
    clean.push_str(&text[last..]);
    (clean, hints)
}

/// Renders hints into `text` as `<hint text="..."/>` markers, in offset order.
pub fn render_hints(text: &str, hints: &[HintMarker]) -> String {
    let mut sorted: Vec<&HintMarker> = hints.iter().collect();
    sorted.sort_by_key(|it| it.offset);
    let mut result = String::with_capacity(text.len());
    let mut last = 0;
    for hint in sorted {
        let offset = usize::from(hint.offset);
        result.push_str(&text[last..offset]);
        let _ = write!(result, "<hint text=\"{}\"/>", escape_attr(&hint.text));
        last = offset;
    }
    result.push_str(&text[last..]);
    result
}

/// A folding region written as `<fold text='...'>...</fold>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoldMarker {
    pub range: TextRange,
    pub placeholder: String,
    /// `expand='false'`: collapsed by default.
    pub collapsed_by_default: bool,
}

/// Removes `<fold text='...'>` markup, `CodeInsightTestFixture.testFolding`.
#[track_caller]
pub fn extract_folds(text: &str) -> (String, Vec<FoldMarker>) {
    let regex = Regex::new(r"<fold\s+text='([^']*)'(?:\s+expand='(true|false)')?\s*>|</fold>")
        .expect("invariant: a valid fold regex");
    let mut clean = String::with_capacity(text.len());
    let mut folds = Vec::new();
    let mut open: Vec<(TextSize, String, bool)> = Vec::new();
    let mut last = 0;
    for captures in regex.captures_iter(text) {
        let whole = captures.get(0).expect("invariant: group 0 exists");
        clean.push_str(&text[last..whole.start()]);
        last = whole.end();
        let offset = text_size(clean.len());
        match captures.get(1) {
            Some(placeholder) => open.push((
                offset,
                placeholder.as_str().to_owned(),
                captures.get(2).is_some_and(|it| it.as_str() == "false"),
            )),
            None => {
                let (start, placeholder, collapsed_by_default) =
                    open.pop().expect("`</fold>` without `<fold>`");
                folds.push(FoldMarker {
                    range: TextRange::new(start, offset),
                    placeholder,
                    collapsed_by_default,
                });
            }
        }
    }
    assert!(open.is_empty(), "unclosed `<fold>` in\n{text}");
    clean.push_str(&text[last..]);
    folds.sort_by_key(|it| (it.range.start(), Reverse(it.range.end())));
    (clean, folds)
}

/// Renders folding regions as `<fold text='...'>` markup, `CodeInsightTestFixtureImpl
/// .getTagsFromSegments` over the regions in the order of the folding model: by start offset,
/// then by end offset. Tags at the same offset come in the order of the regions, opening tags
/// before closing ones of the same region, so a region sharing its start with a longer one opens
/// first.
pub fn render_folds(text: &str, folds: &[FoldMarker]) -> String {
    let mut sorted = folds.to_vec();
    sorted.sort_by_key(|it| (it.range.start(), it.range.end()));
    let mut tags: Vec<(TextSize, String)> = Vec::with_capacity(sorted.len() * 2);
    for fold in &sorted {
        let expand = if fold.collapsed_by_default {
            " expand='false'"
        } else {
            ""
        };
        tags.push((
            fold.range.start(),
            format!("<fold text='{}'{expand}>", fold.placeholder),
        ));
        tags.push((fold.range.end(), "</fold>".to_owned()));
    }
    tags.sort_by_key(|(offset, _)| *offset);
    let mut result = String::with_capacity(text.len());
    let mut last = 0;
    for (offset, tag) in tags {
        let offset = usize::from(offset);
        result.push_str(&text[last..offset]);
        result.push_str(&tag);
        last = offset;
    }
    result.push_str(&text[last..]);
    result
}

/// The markup of inlays in an `InlayDumpUtil` dump: `/*<# ... #>*/` comments, or the bare
/// `<# ... #>` of older platform versions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InlayDumpStyle {
    Comment,
    Bare,
}

impl InlayDumpStyle {
    /// The style of the inlay markup in `text`.
    pub fn of(text: &str) -> InlayDumpStyle {
        if text.contains("/*<#") {
            InlayDumpStyle::Comment
        } else {
            InlayDumpStyle::Bare
        }
    }

    fn pattern(self) -> Regex {
        let pattern = match self {
            InlayDumpStyle::Comment => {
                r"(?ms)^[ \t]*/\*<# block .*?#>\*/[ \t]*(?:\r\n|\r|\n)|/\*<#.*?#>\*/"
            }
            InlayDumpStyle::Bare => r"(?m)^[ \t]*<# block [^#]*#>(?:\r\n|\r|\n)|<#[^#]*#>",
        };
        Regex::new(pattern).expect("invariant: a valid inlay regex")
    }
}

/// An inlay of a dump, `InlayDumpUtil.InlayData`. Block inlays are anchored at line starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InlayDumpEntry {
    pub offset: TextSize,
    pub block: bool,
    pub content: String,
}

/// `InlayDumpUtil.removeInlays`.
pub fn remove_inlays(text: &str, style: InlayDumpStyle) -> String {
    style.pattern().replace_all(text, "").into_owned()
}

/// `InlayDumpUtil.dumpInlays`: renders `inlays` into `source`, in offset order.
pub fn dump_inlays(source: &str, inlays: &[InlayDumpEntry], style: InlayDumpStyle) -> String {
    let mut sorted: Vec<&InlayDumpEntry> = inlays.iter().collect();
    sorted.sort_by_key(|it| it.offset);
    let (open, close) = match style {
        InlayDumpStyle::Comment => ("/*<# ", " #>*/"),
        InlayDumpStyle::Bare => ("<# ", " #>"),
    };
    let mut result = String::with_capacity(source.len());
    let mut last = 0;
    for inlay in sorted {
        let offset = usize::from(inlay.offset);
        result.push_str(&source[last..offset]);
        result.push_str(open);
        if inlay.block {
            result.push_str("block ");
        }
        result.push_str(&inlay.content);
        result.push_str(close);
        if inlay.block {
            result.push('\n');
        }
        last = offset;
    }
    result.push_str(&source[last..]);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closing_tags_without_opening_tag_stay_in_the_text() {
        let markup = parse_highlighting(
            r#"#[cfg(<error desc="x">not()</error>)] <error>a</error>"#,
            STANDARD_HIGHLIGHT_TAGS,
        );
        assert_eq!(markup.text, r#"#[cfg(<error desc="x">not()</error>)] a"#);
        assert_eq!(markup.highlights.len(), 1);
    }

    #[test]
    fn repeated_highlights_match_once() {
        let expected = parse_highlighting("<error descr=\"a\">x</error>", STANDARD_HIGHLIGHT_TAGS);
        let actual = HighlightMarker::new(
            ERROR_MARKER,
            TextRange::new(size(0), size(1)),
            Some("a".to_owned()),
        );
        let check = HighlightCheck::default();
        let (expected, actual) = check.compare(&expected, &[actual.clone(), actual]);
        assert_eq!(expected, actual);
    }

    fn size(offset: u32) -> TextSize {
        TextSize::from(offset)
    }

    #[test]
    fn caret_markers() {
        assert_eq!(replace_caret_marker("a/*caret*/b"), "a<caret>b");
        assert!(has_caret_marker("x/*caret*/"));
        assert!(has_caret_marker("x<caret>"));
        assert!(!has_caret_marker("x"));
        let extracted = extract_carets("fn /*caret*/main() {}");
        assert_eq!(extracted.text, "fn main() {}");
        assert_eq!(extracted.caret(), Some(size(3)));
        assert_eq!(extracted.render(), "fn <caret>main() {}");
    }

    #[test]
    fn selection_markers() {
        let extracted = extract_carets("let x = <selection>1 + <caret>2</selection>;");
        assert_eq!(extracted.text, "let x = 1 + 2;");
        assert_eq!(
            extracted.selection(),
            Some(TextRange::new(size(8), size(13)))
        );
        assert_eq!(extracted.caret(), Some(size(12)));
        assert_eq!(
            extracted.render(),
            "let x = <selection>1 + <caret>2</selection>;"
        );

        let without_caret = extract_carets("<selection>ab</selection>c");
        assert_eq!(without_caret.caret(), Some(size(2)));
        assert_eq!(without_caret.carets[0].caret, None);

        let multiple = extract_carets("a<caret>b<caret>c");
        assert_eq!(multiple.text, "abc");
        assert_eq!(multiple.carets.len(), 2);
        assert_eq!(multiple.carets[1].caret, Some(size(2)));

        assert_eq!(
            replace_selection_marker("/*selection*/a/*selection**/"),
            "<selection>a</selection>"
        );
        assert!(has_selection_marker("<selection>a</selection>"));
    }

    #[test]
    fn line_marker_offsets() {
        let text = "fn foo() {}\n //X\nfn main() {\n    foo();\n  //^\n}\n";
        let x = find_single_line_marker(text, "X", "//");
        assert_eq!(x.data, "");
        assert_eq!(
            &text[usize::from(x.offset)..usize::from(x.offset) + 3],
            "foo"
        );
        let caret = find_single_line_marker(text, "^", "//");
        assert_eq!(
            &text[usize::from(caret.offset)..usize::from(caret.offset) + 3],
            "foo"
        );
    }

    #[test]
    fn line_marker_data_and_clamping() {
        let text = "ab\n          //^ i32 | u32\nlet\n//^\n";
        let markers = find_line_markers(text, "^", "//");
        assert_eq!(markers.len(), 2);
        assert_eq!(markers[0].data, "i32 | u32");
        // Column 12 is past the end of `ab`, so the marker points at the line end.
        assert_eq!(markers[0].offset, size(2));
        assert_eq!(
            markers[1].offset,
            size(usize_to_u32(text.find("let").unwrap()) + 2)
        );
    }

    fn usize_to_u32(value: usize) -> u32 {
        u32::try_from(value).unwrap()
    }

    #[test]
    fn line_marker_counts_characters() {
        let text = "let ä = é;\n      //^\n";
        let marker = find_single_line_marker(text, "^", "//");
        assert_eq!(&text[usize::from(marker.offset)..], "é;\n      //^\n");
    }

    #[test]
    fn hash_comment_prefix() {
        let text = "[dependencies]\nfoo = \"1\"\n #^\n";
        let marker = find_single_line_marker(text, "^", "#");
        assert_eq!(
            &text[usize::from(marker.offset)..usize::from(marker.offset) + 3],
            "o ="
        );
    }

    #[test]
    fn nested_highlighting() {
        let markup = r#"fn main() { <error descr="Outer \"x\""><warning>a</warning> + b</error>; <weak_warning descr="w">c</weak_warning> }"#;
        let parsed = parse_highlighting(markup, STANDARD_HIGHLIGHT_TAGS);
        assert_eq!(parsed.text, "fn main() { a + b; c }");
        assert_eq!(parsed.highlights.len(), 3);
        assert_eq!(parsed.highlights[0].tag, "error");
        assert_eq!(
            parsed.highlights[0].description.as_deref(),
            Some("Outer \"x\"")
        );
        assert_eq!(
            parsed.highlights[0].range,
            TextRange::new(size(12), size(17))
        );
        assert_eq!(parsed.highlights[1].tag, "warning");
        assert_eq!(parsed.highlights[1].description, None);
        assert_eq!(
            render_highlighting(&parsed.text, &parsed.highlights),
            markup
        );
    }

    #[test]
    fn highlighting_ignores_generics() {
        let markup = "fn f<T>(x: Vec<T>) -> <error>Option<i32></error> {}";
        let parsed = parse_highlighting(markup, STANDARD_HIGHLIGHT_TAGS);
        assert_eq!(parsed.text, "fn f<T>(x: Vec<T>) -> Option<i32> {}");
        assert_eq!(parsed.highlights.len(), 1);
    }

    #[test]
    fn color_tags() {
        let markup = "<FUNCTION>foo</FUNCTION>(<FORMAT_PARAMETER>{}</FORMAT_PARAMETER>)";
        let parsed = parse_highlighting(markup, &["FUNCTION", "FORMAT_PARAMETER"]);
        assert_eq!(parsed.text, "foo({})");
        assert_eq!(parsed.highlights.len(), 2);
    }

    #[test]
    fn highlight_comparison() {
        let markup = parse_highlighting(
            "<error>a</error> <warning descr=\"w\">b</warning> <info>c</info>",
            STANDARD_HIGHLIGHT_TAGS,
        );
        let actual = vec![
            HighlightMarker::new("error", TextRange::new(size(0), size(1)), Some("E1".into())),
            HighlightMarker::new(
                "warning",
                TextRange::new(size(2), size(3)),
                Some("w".into()),
            ),
            HighlightMarker::new("info", TextRange::new(size(4), size(5)), None),
        ];
        let check = HighlightCheck::default();
        check.assert_matches(&markup, &actual);

        let wrong = vec![actual[0].clone()];
        let (expected, rendered) = check.compare(&markup, &wrong);
        assert_ne!(expected, rendered);

        let lenient = HighlightCheck {
            check_warnings: false,
            ..HighlightCheck::default()
        };
        lenient.assert_matches(&markup, &wrong);

        let extra = vec![
            actual[0].clone(),
            actual[1].clone(),
            HighlightMarker::new("error", TextRange::new(size(4), size(5)), None),
        ];
        assert_ne!(
            check.compare(&markup, &extra).0,
            check.compare(&markup, &extra).1
        );
        let ignoring = HighlightCheck {
            ignore_extra_highlighting: true,
            ..HighlightCheck::default()
        };
        ignoring.assert_matches(&markup, &extra);
    }

    #[test]
    fn comment_tags_roundtrip() {
        let tags = STANDARD_HIGHLIGHT_TAGS;
        let xml = replace_highlighting_comments_with_xml_tags(
            "a /*error descr=\"x\"*/b/*error**/ c",
            tags,
        );
        assert_eq!(xml, "a <error descr=\"x\">b</error> c");
        assert_eq!(
            replace_highlighting_xml_tags_with_rust_comments(&xml, tags),
            "a /*error descr=\"x\"*/b/*error**/ c"
        );
    }

    #[test]
    fn hints() {
        let (text, hints) = extract_hints(r#"let x<hint text="[:  i32]"/> = 1;"#);
        assert_eq!(text, "let x = 1;");
        assert_eq!(
            hints,
            vec![HintMarker {
                offset: size(5),
                text: "[:  i32]".to_owned()
            }]
        );
        assert_eq!(
            render_hints(&text, &hints),
            r#"let x<hint text="[:  i32]"/> = 1;"#
        );
    }

    #[test]
    fn folds() {
        let markup = "fn main() <fold text='{...}'>{\n    let a = <fold text='{...}' expand='false'>{\n        4\n    }</fold>;\n}</fold>";
        let (text, folds) = extract_folds(markup);
        assert_eq!(text, "fn main() {\n    let a = {\n        4\n    };\n}");
        assert_eq!(folds.len(), 2);
        assert!(folds[1].collapsed_by_default);
        assert_eq!(render_folds(&text, &folds), markup);
    }

    #[test]
    fn inlay_dumps() {
        for (markup, style) in [
            (
                "/*<# block [1 usage] #>*/\ntrait T {\n/*<# block [2 overrides] #>*/\n    fn foo() {}\n}",
                InlayDumpStyle::Comment,
            ),
            (
                "<# block [1 usage] #>\ntrait T {\n<# block [2 overrides] #>\n    fn foo() {}\n}",
                InlayDumpStyle::Bare,
            ),
        ] {
            assert_eq!(InlayDumpStyle::of(markup), style);
            let source = remove_inlays(markup, style);
            assert_eq!(source, "trait T {\n    fn foo() {}\n}");
            let inlays = [
                InlayDumpEntry {
                    offset: size(0),
                    block: true,
                    content: "[1 usage]".to_owned(),
                },
                InlayDumpEntry {
                    offset: size(10),
                    block: true,
                    content: "[2 overrides]".to_owned(),
                },
            ];
            assert_eq!(dump_inlays(&source, &inlays, style), markup);
        }
    }
}
