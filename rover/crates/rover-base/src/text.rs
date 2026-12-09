use std::cmp::Ordering;
use std::fmt;
use std::ops::{Add, AddAssign, Index, IndexMut, Range, Sub, SubAssign};

/// A UTF-8 byte offset or length in a text.
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TextSize(u32);

impl TextSize {
    pub const ZERO: TextSize = TextSize(0);

    pub const fn new(raw: u32) -> TextSize {
        TextSize(raw)
    }

    /// The UTF-8 length of `text`.
    ///
    /// Panics if `text` is longer than `u32::MAX` bytes; Rover does not support such files.
    pub fn of(text: &str) -> TextSize {
        TextSize::try_from(text.len()).expect("text is longer than u32::MAX bytes")
    }

    pub const fn raw(self) -> u32 {
        self.0
    }

    pub fn checked_add(self, rhs: TextSize) -> Option<TextSize> {
        self.0.checked_add(rhs.0).map(TextSize)
    }

    pub fn checked_sub(self, rhs: TextSize) -> Option<TextSize> {
        self.0.checked_sub(rhs.0).map(TextSize)
    }

    pub fn saturating_sub(self, rhs: TextSize) -> TextSize {
        TextSize(self.0.saturating_sub(rhs.0))
    }
}

impl fmt::Debug for TextSize {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl fmt::Display for TextSize {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl From<u32> for TextSize {
    fn from(raw: u32) -> TextSize {
        TextSize(raw)
    }
}

impl From<TextSize> for u32 {
    fn from(size: TextSize) -> u32 {
        size.0
    }
}

impl From<TextSize> for usize {
    fn from(size: TextSize) -> usize {
        size.0 as usize
    }
}

impl TryFrom<usize> for TextSize {
    type Error = std::num::TryFromIntError;

    fn try_from(value: usize) -> Result<TextSize, Self::Error> {
        u32::try_from(value).map(TextSize)
    }
}

impl Add for TextSize {
    type Output = TextSize;

    fn add(self, rhs: TextSize) -> TextSize {
        TextSize(self.0 + rhs.0)
    }
}

impl Sub for TextSize {
    type Output = TextSize;

    fn sub(self, rhs: TextSize) -> TextSize {
        TextSize(self.0 - rhs.0)
    }
}

impl AddAssign for TextSize {
    fn add_assign(&mut self, rhs: TextSize) {
        *self = *self + rhs;
    }
}

impl SubAssign for TextSize {
    fn sub_assign(&mut self, rhs: TextSize) {
        *self = *self - rhs;
    }
}

impl std::iter::Sum for TextSize {
    fn sum<I: Iterator<Item = TextSize>>(iter: I) -> TextSize {
        iter.fold(TextSize::ZERO, Add::add)
    }
}

/// A half-open range `[start, end)` of UTF-8 byte offsets, the equivalent of IntelliJ's `TextRange`.
///
/// Ranges order lexicographically by `(start, end)`.
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TextRange {
    start: TextSize,
    end: TextSize,
}

impl TextRange {
    pub const EMPTY_RANGE: TextRange = TextRange {
        start: TextSize::ZERO,
        end: TextSize::ZERO,
    };

    /// Panics if `end < start`.
    pub const fn new(start: TextSize, end: TextSize) -> TextRange {
        assert!(start.0 <= end.0, "invalid text range: start > end");
        TextRange { start, end }
    }

    /// Returns `None` instead of panicking when `end < start`.
    pub const fn try_new(start: TextSize, end: TextSize) -> Option<TextRange> {
        if start.0 <= end.0 {
            Some(TextRange { start, end })
        } else {
            None
        }
    }

    /// The range `[offset, offset + len)`, IntelliJ's `TextRange.from`.
    pub fn at(offset: TextSize, len: TextSize) -> TextRange {
        TextRange::new(offset, offset + len)
    }

    pub const fn empty(offset: TextSize) -> TextRange {
        TextRange {
            start: offset,
            end: offset,
        }
    }

    pub const fn up_to(end: TextSize) -> TextRange {
        TextRange {
            start: TextSize::ZERO,
            end,
        }
    }

    /// The range covering all of `text`.
    pub fn all_of(text: &str) -> TextRange {
        TextRange::up_to(TextSize::of(text))
    }

    pub const fn start(self) -> TextSize {
        self.start
    }

    pub const fn end(self) -> TextSize {
        self.end
    }

    pub const fn len(self) -> TextSize {
        TextSize(self.end.0 - self.start.0)
    }

    pub const fn is_empty(self) -> bool {
        self.start.0 == self.end.0
    }

    /// Whether `offset` lies inside the range, excluding the end.
    pub fn contains(self, offset: TextSize) -> bool {
        self.start <= offset && offset < self.end
    }

    /// Whether `offset` lies inside the range, including the end (IntelliJ's `containsOffset`).
    pub fn contains_inclusive(self, offset: TextSize) -> bool {
        self.start <= offset && offset <= self.end
    }

    pub fn contains_range(self, other: TextRange) -> bool {
        self.start <= other.start && other.end <= self.end
    }

    /// Whether the ranges overlap or touch.
    pub fn intersects(self, other: TextRange) -> bool {
        self.start.max(other.start) <= self.end.min(other.end)
    }

    /// Whether the ranges share at least one offset.
    pub fn intersects_strict(self, other: TextRange) -> bool {
        self.start.max(other.start) < self.end.min(other.end)
    }

    /// The common part of both ranges, or `None` when they are disjoint. Touching ranges
    /// intersect in an empty range.
    pub fn intersect(self, other: TextRange) -> Option<TextRange> {
        TextRange::try_new(self.start.max(other.start), self.end.min(other.end))
    }

    /// The smallest range containing both ranges (IntelliJ's `union`).
    pub fn cover(self, other: TextRange) -> TextRange {
        TextRange {
            start: self.start.min(other.start),
            end: self.end.max(other.end),
        }
    }

    pub fn cover_offset(self, offset: TextSize) -> TextRange {
        self.cover(TextRange::empty(offset))
    }

    /// Converts a range relative to `self` into an absolute one.
    ///
    /// Panics if `sub_range` ends past the length of `self`.
    pub fn cut_out(self, sub_range: TextRange) -> TextRange {
        assert!(
            sub_range.end <= self.len(),
            "sub range {sub_range:?} does not fit into {self:?}"
        );
        sub_range + self.start
    }

    /// Converts `self` into a range relative to `outer.start()`, or `None` if it does not lie
    /// inside `outer`.
    pub fn relative_to(self, outer: TextRange) -> Option<TextRange> {
        if outer.contains_range(self) {
            self.checked_sub(outer.start)
        } else {
            None
        }
    }

    pub fn checked_add(self, offset: TextSize) -> Option<TextRange> {
        Some(TextRange {
            start: self.start.checked_add(offset)?,
            end: self.end.checked_add(offset)?,
        })
    }

    pub fn checked_sub(self, offset: TextSize) -> Option<TextRange> {
        Some(TextRange {
            start: self.start.checked_sub(offset)?,
            end: self.end.checked_sub(offset)?,
        })
    }

    pub fn shift_right(self, delta: TextSize) -> TextRange {
        self + delta
    }

    pub fn shift_left(self, delta: TextSize) -> TextRange {
        self - delta
    }

    /// Changes the length of the range by `length_delta`, keeping its start.
    ///
    /// Panics if the resulting length would be negative or overflow.
    pub fn grown(self, length_delta: i64) -> TextRange {
        let len = i64::from(self.len().0) + length_delta;
        let len = u32::try_from(len).expect("grown range has an invalid length");
        TextRange::at(self.start, TextSize(len))
    }

    /// Compares an offset-free notion of position: `Less` if `self` lies entirely before
    /// `other`, `Greater` if entirely after, and `Equal` if they overlap.
    pub fn ordering(self, other: TextRange) -> Ordering {
        if self.end <= other.start {
            Ordering::Less
        } else if other.end <= self.start {
            Ordering::Greater
        } else {
            Ordering::Equal
        }
    }

    pub fn substring(self, text: &str) -> &str {
        &text[self]
    }

    /// Replaces the part of `original` covered by this range with `replacement`.
    pub fn replace(self, original: &str, replacement: &str) -> String {
        let mut result = String::with_capacity(original.len() + replacement.len());
        result.push_str(&original[..usize::from(self.start)]);
        result.push_str(replacement);
        result.push_str(&original[usize::from(self.end)..]);
        result
    }
}

impl fmt::Debug for TextRange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}..{}", self.start.0, self.end.0)
    }
}

impl fmt::Display for TextRange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "({},{})", self.start.0, self.end.0)
    }
}

impl From<TextRange> for Range<usize> {
    fn from(range: TextRange) -> Range<usize> {
        range.start.into()..range.end.into()
    }
}

impl Add<TextSize> for TextRange {
    type Output = TextRange;

    fn add(self, offset: TextSize) -> TextRange {
        TextRange {
            start: self.start + offset,
            end: self.end + offset,
        }
    }
}

impl Sub<TextSize> for TextRange {
    type Output = TextRange;

    fn sub(self, offset: TextSize) -> TextRange {
        TextRange {
            start: self.start - offset,
            end: self.end - offset,
        }
    }
}

impl AddAssign<TextSize> for TextRange {
    fn add_assign(&mut self, offset: TextSize) {
        *self = *self + offset;
    }
}

impl SubAssign<TextSize> for TextRange {
    fn sub_assign(&mut self, offset: TextSize) {
        *self = *self - offset;
    }
}

impl Index<TextRange> for str {
    type Output = str;

    fn index(&self, range: TextRange) -> &str {
        &self[Range::<usize>::from(range)]
    }
}

impl Index<TextRange> for String {
    type Output = str;

    fn index(&self, range: TextRange) -> &str {
        &self.as_str()[range]
    }
}

impl IndexMut<TextRange> for str {
    fn index_mut(&mut self, range: TextRange) -> &mut str {
        &mut self[Range::<usize>::from(range)]
    }
}

/// A zero-based line and UTF-8 byte column.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LineCol {
    pub line: u32,
    pub col: u32,
}

/// A zero-based line and UTF-16 code unit column, as used by LSP.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LineColUtf16 {
    pub line: u32,
    pub col: u32,
}

/// A non-ASCII character inside a line, stored as a UTF-8 column range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct WideChar {
    start: u32,
    end: u32,
}

impl WideChar {
    fn len_utf8(self) -> u32 {
        self.end - self.start
    }

    fn len_utf16(self) -> u32 {
        if self.len_utf8() == 4 { 2 } else { 1 }
    }
}

/// Maps UTF-8 byte offsets to line/column positions and back. Lines are separated by `\n`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineIndex {
    /// Offset of the first byte of every line; the first entry is always zero.
    line_starts: Vec<TextSize>,
    /// Non-ASCII characters per line, only for lines that contain any.
    wide_chars: Vec<(u32, Vec<WideChar>)>,
    len: TextSize,
}

impl LineIndex {
    pub fn new(text: &str) -> LineIndex {
        let mut line_starts = vec![TextSize::ZERO];
        let mut wide_chars = Vec::new();
        let mut line_wide_chars = Vec::new();
        let mut line = 0u32;
        let mut line_start = 0usize;

        for (offset, char) in text.char_indices() {
            if char == '\n' {
                if !line_wide_chars.is_empty() {
                    wide_chars.push((line, std::mem::take(&mut line_wide_chars)));
                }
                line += 1;
                line_start = offset + 1;
                line_starts.push(
                    TextSize::try_from(line_start).expect("text is longer than u32::MAX bytes"),
                );
            } else if !char.is_ascii() {
                let start = (offset - line_start) as u32;
                line_wide_chars.push(WideChar {
                    start,
                    end: start + char.len_utf8() as u32,
                });
            }
        }
        if !line_wide_chars.is_empty() {
            wide_chars.push((line, line_wide_chars));
        }

        LineIndex {
            line_starts,
            wide_chars,
            len: TextSize::of(text),
        }
    }

    pub fn len(&self) -> TextSize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == TextSize::ZERO
    }

    pub fn line_count(&self) -> u32 {
        self.line_starts.len() as u32
    }

    /// The range of `line`, including its trailing `\n` if any.
    pub fn line_range(&self, line: u32) -> Option<TextRange> {
        let start = *self.line_starts.get(line as usize)?;
        let end = self
            .line_starts
            .get(line as usize + 1)
            .copied()
            .unwrap_or(self.len);
        Some(TextRange::new(start, end))
    }

    /// Returns `None` if `offset` is past the end of the text.
    pub fn line_col(&self, offset: TextSize) -> Option<LineCol> {
        if offset > self.len {
            return None;
        }
        let line = self.line_starts.partition_point(|&start| start <= offset) - 1;
        let col = offset - self.line_starts[line];
        Some(LineCol {
            line: line as u32,
            col: col.raw(),
        })
    }

    /// Returns `None` if the line does not exist or the column is past its end.
    pub fn offset(&self, line_col: LineCol) -> Option<TextSize> {
        let range = self.line_range(line_col.line)?;
        let offset = range.start().checked_add(TextSize(line_col.col))?;
        (offset <= range.end()).then_some(offset)
    }

    pub fn line_col_utf16(&self, offset: TextSize) -> Option<LineColUtf16> {
        self.line_col(offset)
            .map(|line_col| self.to_utf16(line_col))
    }

    pub fn offset_utf16(&self, line_col: LineColUtf16) -> Option<TextSize> {
        self.offset(self.to_utf8(line_col))
    }

    pub fn to_utf16(&self, line_col: LineCol) -> LineColUtf16 {
        let mut col = line_col.col;
        for wide_char in self.line_wide_chars(line_col.line) {
            if wide_char.start >= line_col.col {
                break;
            }
            col -= wide_char.len_utf8() - wide_char.len_utf16();
        }
        LineColUtf16 {
            line: line_col.line,
            col,
        }
    }

    /// A UTF-16 column pointing into the middle of a surrogate pair maps to the end of that
    /// character.
    pub fn to_utf8(&self, line_col: LineColUtf16) -> LineCol {
        let mut col = line_col.col;
        for wide_char in self.line_wide_chars(line_col.line) {
            if wide_char.start >= col {
                break;
            }
            col += wide_char.len_utf8() - wide_char.len_utf16();
            col = col.max(wide_char.end);
        }
        LineCol {
            line: line_col.line,
            col,
        }
    }

    fn line_wide_chars(&self, line: u32) -> &[WideChar] {
        match self
            .wide_chars
            .binary_search_by_key(&line, |(line, _)| *line)
        {
            Ok(index) => &self.wide_chars[index].1,
            Err(_) => &[],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn range(start: u32, end: u32) -> TextRange {
        TextRange::new(TextSize::new(start), TextSize::new(end))
    }

    #[test]
    fn text_range_containment() {
        let r = range(2, 5);
        assert!(r.contains(2.into()));
        assert!(!r.contains(5.into()));
        assert!(r.contains_inclusive(5.into()));
        assert!(r.contains_range(range(3, 5)));
        assert!(r.contains_range(range(5, 5)));
        assert!(!r.contains_range(range(1, 3)));
        assert_eq!(r.len(), TextSize::new(3));
        assert!(range(4, 4).is_empty());
    }

    #[test]
    fn text_range_intersection_and_cover() {
        assert!(range(0, 2).intersects(range(2, 4)));
        assert!(!range(0, 2).intersects_strict(range(2, 4)));
        assert!(range(0, 3).intersects_strict(range(2, 4)));
        assert_eq!(range(0, 2).intersect(range(2, 4)), Some(range(2, 2)));
        assert_eq!(range(0, 3).intersect(range(2, 4)), Some(range(2, 3)));
        assert_eq!(range(0, 1).intersect(range(2, 4)), None);
        assert_eq!(range(0, 1).cover(range(3, 4)), range(0, 4));
        assert_eq!(range(3, 4).cover_offset(1.into()), range(1, 4));
    }

    #[test]
    fn text_range_arithmetic() {
        assert_eq!(range(1, 3) + TextSize::new(2), range(3, 5));
        assert_eq!(range(3, 5).shift_left(3.into()), range(0, 2));
        assert_eq!(range(3, 5).checked_sub(4.into()), None);
        assert_eq!(range(3, 5).grown(2), range(3, 7));
        assert_eq!(range(3, 5).grown(-2), range(3, 3));
        assert_eq!(range(10, 20).cut_out(range(2, 5)), range(12, 15));
        assert_eq!(range(12, 14).relative_to(range(10, 20)), Some(range(2, 4)));
        assert_eq!(range(8, 14).relative_to(range(10, 20)), None);
        assert_eq!(TextRange::at(3.into(), 4.into()), range(3, 7));
    }

    #[test]
    fn text_range_ordering_and_slicing() {
        assert!(range(1, 5) < range(2, 3));
        assert!(range(1, 2) < range(1, 3));
        assert_eq!(range(0, 2).ordering(range(2, 3)), Ordering::Less);
        assert_eq!(range(3, 4).ordering(range(2, 3)), Ordering::Greater);
        assert_eq!(range(1, 3).ordering(range(2, 4)), Ordering::Equal);

        let text = "hello world";
        assert_eq!(&text[range(6, 11)], "world");
        assert_eq!(range(0, 5).substring(text), "hello");
        assert_eq!(range(0, 5).replace(text, "goodbye"), "goodbye world");
        assert_eq!(TextRange::all_of(text), range(0, 11));
        assert_eq!(range(1, 2).to_string(), "(1,2)");
        assert_eq!(format!("{:?}", range(1, 2)), "1..2");
    }

    #[test]
    #[should_panic]
    fn text_range_rejects_inverted_bounds() {
        range(3, 2);
    }

    #[test]
    fn line_index_utf8() {
        let text = "fn main() {\n    foo();\n}\n";
        let index = LineIndex::new(text);
        assert_eq!(index.line_count(), 4);
        assert_eq!(index.line_col(0.into()), Some(LineCol { line: 0, col: 0 }));
        assert_eq!(
            index.line_col(11.into()),
            Some(LineCol { line: 0, col: 11 })
        );
        assert_eq!(index.line_col(12.into()), Some(LineCol { line: 1, col: 0 }));
        assert_eq!(index.line_col(16.into()), Some(LineCol { line: 1, col: 4 }));
        assert_eq!(
            index.line_col(TextSize::of(text)),
            Some(LineCol { line: 3, col: 0 })
        );
        assert_eq!(index.line_col(TextSize::of(text) + TextSize::new(1)), None);

        assert_eq!(index.offset(LineCol { line: 1, col: 4 }), Some(16.into()));
        assert_eq!(index.offset(LineCol { line: 1, col: 11 }), Some(23.into()));
        assert_eq!(index.offset(LineCol { line: 1, col: 12 }), None);
        assert_eq!(index.offset(LineCol { line: 4, col: 0 }), None);
        assert_eq!(index.line_range(1), Some(range(12, 23)));
    }

    #[test]
    fn line_index_utf16() {
        let text = "a\nλb𝔸c\n";
        let index = LineIndex::new(text);
        // 'λ' is 2 bytes / 1 unit, '𝔸' is 4 bytes / 2 units.
        let c_offset = TextSize::new(2 + 2 + 1 + 4);
        assert_eq!(&text[TextRange::at(c_offset, 1.into())], "c");
        assert_eq!(index.line_col(c_offset), Some(LineCol { line: 1, col: 7 }));
        assert_eq!(
            index.line_col_utf16(c_offset),
            Some(LineColUtf16 { line: 1, col: 4 })
        );
        assert_eq!(
            index.offset_utf16(LineColUtf16 { line: 1, col: 4 }),
            Some(c_offset)
        );
        assert_eq!(
            index.offset_utf16(LineColUtf16 { line: 1, col: 1 }),
            Some(4.into())
        );
        assert_eq!(
            index.to_utf8(LineColUtf16 { line: 1, col: 3 }),
            LineCol { line: 1, col: 7 }
        );
        assert_eq!(
            index.to_utf16(LineCol { line: 0, col: 1 }),
            LineColUtf16 { line: 0, col: 1 }
        );

        for (offset, _) in text.char_indices() {
            let offset = TextSize::try_from(offset).unwrap();
            let line_col = index.line_col_utf16(offset).unwrap();
            assert_eq!(index.offset_utf16(line_col), Some(offset));
        }
    }
}
