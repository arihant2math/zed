use std::fmt;

use rover_base::text::{TextRange, TextSize};

/// Replaces the text in `delete` with `insert`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Indel {
    pub insert: String,
    pub delete: TextRange,
}

impl Indel {
    pub fn insert(offset: TextSize, text: impl Into<String>) -> Indel {
        Indel::replace(TextRange::empty(offset), text)
    }

    pub fn delete(range: TextRange) -> Indel {
        Indel::replace(range, String::new())
    }

    pub fn replace(range: TextRange, text: impl Into<String>) -> Indel {
        Indel {
            insert: text.into(),
            delete: range,
        }
    }

    pub fn is_noop(&self) -> bool {
        self.delete.is_empty() && self.insert.is_empty()
    }

    pub fn apply(&self, text: &mut String) {
        let range: std::ops::Range<usize> = self.delete.into();
        text.replace_range(range, &self.insert);
    }

    fn len_delta(&self) -> i64 {
        i64::from(u32::from(TextSize::of(&self.insert))) - i64::from(u32::from(self.delete.len()))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TextEditError {
    #[error("text edits {first:?} and {second:?} overlap")]
    Overlapping { first: TextRange, second: TextRange },
    #[error("text edit {range:?} is out of bounds of a text of length {len:?}")]
    OutOfBounds { range: TextRange, len: TextSize },
}

/// A set of sorted, non-overlapping [`Indel`]s, all relative to the original text.
#[derive(Default, Clone, PartialEq, Eq, Hash)]
pub struct TextEdit {
    indels: Vec<Indel>,
}

impl TextEdit {
    pub fn builder() -> TextEditBuilder {
        TextEditBuilder::default()
    }

    pub fn insert(offset: TextSize, text: impl Into<String>) -> TextEdit {
        TextEdit {
            indels: vec![Indel::insert(offset, text)],
        }
    }

    pub fn delete(range: TextRange) -> TextEdit {
        TextEdit {
            indels: vec![Indel::delete(range)],
        }
    }

    pub fn replace(range: TextRange, text: impl Into<String>) -> TextEdit {
        TextEdit {
            indels: vec![Indel::replace(range, text)],
        }
    }

    /// Sorts `indels` by position, keeping insertions at the same offset in order, and checks
    /// that no two of them overlap.
    pub fn from_indels(mut indels: Vec<Indel>) -> Result<TextEdit, TextEditError> {
        indels.retain(|indel| !indel.is_noop());
        indels.sort_by_key(|indel| (indel.delete.start(), indel.delete.end()));
        for pair in indels.windows(2) {
            let (first, second) = (pair[0].delete, pair[1].delete);
            if first.end() > second.start() {
                return Err(TextEditError::Overlapping { first, second });
            }
        }
        Ok(TextEdit { indels })
    }

    pub fn is_empty(&self) -> bool {
        self.indels.is_empty()
    }

    pub fn len(&self) -> usize {
        self.indels.len()
    }

    pub fn iter(&self) -> std::slice::Iter<'_, Indel> {
        self.indels.iter()
    }

    pub fn into_indels(self) -> Vec<Indel> {
        self.indels
    }

    /// Applies the edit. An edit that does not fit `text` is logged and leaves it unchanged.
    pub fn apply(&self, text: &str) -> String {
        self.try_apply(text).unwrap_or_else(|error| {
            tracing::error!("{error}");
            text.to_owned()
        })
    }

    /// Applies the edit, failing if any indel lies outside of `text`.
    pub fn try_apply(&self, text: &str) -> Result<String, TextEditError> {
        let len = TextSize::of(text);
        let mut result = String::with_capacity(text.len());
        let mut copied = TextSize::ZERO;
        for indel in &self.indels {
            if indel.delete.end() > len
                || !text.is_char_boundary(indel.delete.start().into())
                || !text.is_char_boundary(indel.delete.end().into())
            {
                return Err(TextEditError::OutOfBounds {
                    range: indel.delete,
                    len,
                });
            }
            result.push_str(&text[TextRange::new(copied, indel.delete.start())]);
            result.push_str(&indel.insert);
            copied = indel.delete.end();
        }
        result.push_str(&text[TextRange::new(copied, len)]);
        Ok(result)
    }

    /// Maps an offset in the original text to the edited text, or `None` if the offset lies
    /// strictly inside a deleted range.
    pub fn apply_to_offset(&self, offset: TextSize) -> Option<TextSize> {
        let mut result = i64::from(u32::from(offset));
        for indel in &self.indels {
            if indel.delete.start() >= offset {
                break;
            }
            if offset < indel.delete.end() {
                return None;
            }
            result += indel.len_delta();
        }
        u32::try_from(result).ok().map(TextSize::new)
    }

    /// Maps a range in the original text to the edited text, or `None` if one of its ends lies
    /// inside a deleted range.
    pub fn apply_to_range(&self, range: TextRange) -> Option<TextRange> {
        let start = self.apply_to_offset(range.start())?;
        let end = self.apply_to_offset(range.end())?;
        TextRange::try_new(start, end)
    }

    /// Merges two edits of the same original text, failing if they overlap.
    pub fn union(self, other: TextEdit) -> Result<TextEdit, TextEditError> {
        let mut indels = self.indels;
        indels.extend(other.indels);
        TextEdit::from_indels(indels)
    }

    /// The length of the text after applying the edit to a text of `len`.
    pub fn change_total_len(&self, len: TextSize) -> Option<TextSize> {
        let delta: i64 = self.indels.iter().map(Indel::len_delta).sum();
        u32::try_from(i64::from(u32::from(len)) + delta)
            .ok()
            .map(TextSize::new)
    }
}

impl fmt::Debug for TextEdit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(&self.indels).finish()
    }
}

impl IntoIterator for TextEdit {
    type Item = Indel;
    type IntoIter = std::vec::IntoIter<Indel>;

    fn into_iter(self) -> Self::IntoIter {
        self.indels.into_iter()
    }
}

impl<'a> IntoIterator for &'a TextEdit {
    type Item = &'a Indel;
    type IntoIter = std::slice::Iter<'a, Indel>;

    fn into_iter(self) -> Self::IntoIter {
        self.indels.iter()
    }
}

#[derive(Debug, Default, Clone)]
pub struct TextEditBuilder {
    indels: Vec<Indel>,
}

impl TextEditBuilder {
    pub fn replace(&mut self, range: TextRange, text: impl Into<String>) {
        self.indel(Indel::replace(range, text));
    }

    pub fn delete(&mut self, range: TextRange) {
        self.indel(Indel::delete(range));
    }

    pub fn insert(&mut self, offset: TextSize, text: impl Into<String>) {
        self.indel(Indel::insert(offset, text));
    }

    pub fn indel(&mut self, indel: Indel) {
        self.indels.push(indel);
    }

    pub fn is_empty(&self) -> bool {
        self.indels.is_empty()
    }

    /// Validates that no two recorded indels overlap and returns them sorted.
    pub fn finish(self) -> Result<TextEdit, TextEditError> {
        TextEdit::from_indels(self.indels)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn range(start: u32, end: u32) -> TextRange {
        TextRange::new(TextSize::new(start), TextSize::new(end))
    }

    #[test]
    fn applies_sorted_edits() {
        let mut builder = TextEdit::builder();
        builder.replace(range(6, 11), "rover");
        builder.insert(TextSize::new(0), "<");
        builder.delete(range(5, 6));
        builder.insert(TextSize::new(11), ">");
        let edit = builder.finish().unwrap();
        assert_eq!(edit.len(), 4);
        assert_eq!(edit.apply("hello world"), "<hellorover>");
        assert_eq!(
            edit.change_total_len(TextSize::new(11)),
            Some(TextSize::new(12))
        );
    }

    #[test]
    fn insertions_at_same_offset_keep_order() {
        let mut builder = TextEdit::builder();
        builder.insert(TextSize::new(1), "a");
        builder.insert(TextSize::new(1), "b");
        builder.replace(range(1, 2), "c");
        assert_eq!(builder.finish().unwrap().apply("xyz"), "xabcz");
    }

    #[test]
    fn rejects_overlaps() {
        let mut builder = TextEdit::builder();
        builder.delete(range(0, 5));
        builder.replace(range(4, 6), "x");
        assert_eq!(
            builder.finish(),
            Err(TextEditError::Overlapping {
                first: range(0, 5),
                second: range(4, 6)
            })
        );
        let edit = TextEdit::delete(range(0, 2));
        assert!(
            edit.clone()
                .union(TextEdit::insert(TextSize::new(1), "x"))
                .is_err()
        );
        assert!(edit.union(TextEdit::insert(TextSize::new(2), "x")).is_ok());
    }

    #[test]
    fn rejects_out_of_bounds() {
        let edit = TextEdit::delete(range(2, 9));
        assert!(matches!(
            edit.try_apply("abc"),
            Err(TextEditError::OutOfBounds { .. })
        ));
        let edit = TextEdit::delete(range(1, 2));
        assert!(edit.try_apply("é").is_err());
        assert_eq!(edit.apply("é"), "é");
    }

    #[test]
    fn maps_offsets() {
        let mut builder = TextEdit::builder();
        builder.replace(range(2, 4), "xyz");
        builder.insert(TextSize::new(6), "!!");
        let edit = builder.finish().unwrap();
        let map = |offset| edit.apply_to_offset(TextSize::new(offset)).map(u32::from);
        assert_eq!(map(0), Some(0));
        assert_eq!(map(2), Some(2));
        assert_eq!(map(3), None);
        assert_eq!(map(4), Some(5));
        assert_eq!(map(6), Some(7));
        assert_eq!(map(7), Some(10));
        assert_eq!(edit.apply_to_range(range(4, 7)), Some(range(5, 10)));
        assert_eq!(edit.apply_to_range(range(3, 7)), None);
    }
}
