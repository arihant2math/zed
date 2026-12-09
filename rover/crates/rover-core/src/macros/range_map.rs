//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/RangeMap.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/MappedText.kt

use std::io::{self, Read, Write};

use rover_base::stdext::io::{IoDataInputExt, IoDataOutputExt};
use rover_base::text::{TextRange, TextSize};

/// A bidirectional mapping between offsets in a macro expansion (`dst`) and offsets in the
/// macro call body (`src`).
///
/// Equality is meaningful: it is used to track changes of macro expansions.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct RangeMap {
    ranges: Vec<MappedTextRange>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StickTo {
    Left,
    Right,
    Any,
}

impl RangeMap {
    pub const EMPTY: RangeMap = RangeMap { ranges: Vec::new() };

    pub fn new(ranges: Vec<MappedTextRange>) -> RangeMap {
        RangeMap { ranges }
    }

    pub fn from_range(range: MappedTextRange) -> RangeMap {
        RangeMap {
            ranges: vec![range],
        }
    }

    pub fn ranges(&self) -> &[MappedTextRange] {
        &self.ranges
    }

    pub fn into_ranges(self) -> Vec<MappedTextRange> {
        self.ranges
    }

    pub fn is_empty(&self) -> bool {
        self.ranges.is_empty()
    }

    pub fn map_offset_from_expansion_to_call_body(
        &self,
        offset: u32,
        stick_to: StickTo,
    ) -> Option<u32> {
        match stick_to {
            StickTo::Left => self.map_offset_from_expansion_to_call_body_bool(offset, true),
            StickTo::Right => self.map_offset_from_expansion_to_call_body_bool(offset, false),
            StickTo::Any => self
                .map_offset_from_expansion_to_call_body_bool(offset, false)
                .or_else(|| self.map_offset_from_expansion_to_call_body_bool(offset, true)),
        }
    }

    /// Maps `offset` if exactly one range covers it. With `stick_to_left`, the end offset of
    /// a range is considered covered too.
    pub fn map_offset_from_expansion_to_call_body_bool(
        &self,
        offset: u32,
        stick_to_left: bool,
    ) -> Option<u32> {
        let mut matching = self.ranges.iter().filter(|range| {
            offset >= range.dst_offset
                && (offset < range.dst_end_offset()
                    || stick_to_left && offset == range.dst_end_offset())
        });
        let range = matching.next()?;
        if matching.next().is_some() {
            return None;
        }
        Some(range.src_offset + (offset - range.dst_offset))
    }

    pub fn map_offset_from_call_body_to_expansion(&self, offset: u32) -> Vec<u32> {
        self.ranges
            .iter()
            .filter(|range| offset >= range.src_offset && offset < range.src_end_offset())
            .map(|range| range.dst_offset + (offset - range.src_offset))
            .collect()
    }

    pub fn map_text_range_from_expansion_to_call_body(
        &self,
        to_map: TextRange,
    ) -> Vec<MappedTextRange> {
        self.ranges
            .iter()
            .filter_map(|range| range.dst_intersection(to_map))
            .collect()
    }

    /// Maps the `src` part of `to_map` (an offset in this map's expansion) to this map's call
    /// body, keeping the `dst` part of `to_map`.
    pub fn map_mapped_text_range_from_expansion_to_call_body(
        &self,
        to_map: MappedTextRange,
    ) -> Vec<MappedTextRange> {
        self.map_text_range_from_expansion_to_call_body(to_map.src_range())
            .into_iter()
            .map(|mapped| {
                MappedTextRange::new(
                    mapped.src_offset,
                    to_map.dst_offset + (mapped.dst_offset - to_map.src_offset),
                    mapped.length,
                )
            })
            .collect()
    }

    /// Composes two maps: `other` maps some text to this map's expansion; the result maps that
    /// text to this map's call body.
    pub fn map_all(&self, other: &RangeMap) -> RangeMap {
        RangeMap::new(
            other
                .ranges
                .iter()
                .flat_map(|&range| self.map_mapped_text_range_from_expansion_to_call_body(range))
                .collect(),
        )
    }

    pub fn write_to(&self, data: &mut (impl Write + ?Sized)) -> io::Result<()> {
        data.write_all(&(self.ranges.len() as i32).to_be_bytes())?;
        for range in &self.ranges {
            data.write_var_int(range.src_offset as i32)?;
            data.write_var_int(range.dst_offset as i32)?;
            data.write_var_int(range.length as i32)?;
        }
        Ok(())
    }

    pub fn read_from(data: &mut (impl Read + ?Sized)) -> io::Result<RangeMap> {
        let mut size = [0; 4];
        data.read_exact(&mut size)?;
        let size = i32::from_be_bytes(size);
        let size = usize::try_from(size).map_err(|_| invalid_data("negative range count"))?;
        let mut ranges = Vec::with_capacity(size.min(1024));
        for _ in 0..size {
            let src_offset = read_non_negative(data)?;
            let dst_offset = read_non_negative(data)?;
            let length = read_non_negative(data)?;
            if length == 0 {
                return Err(invalid_data("empty mapped range"));
            }
            ranges.push(MappedTextRange::new(src_offset, dst_offset, length));
        }
        Ok(RangeMap { ranges })
    }
}

impl From<Vec<MappedTextRange>> for RangeMap {
    fn from(ranges: Vec<MappedTextRange>) -> RangeMap {
        RangeMap::new(ranges)
    }
}

fn read_non_negative(data: &mut (impl Read + ?Sized)) -> io::Result<u32> {
    u32::try_from(data.read_var_int()?).map_err(|_| invalid_data("negative offset"))
}

fn invalid_data(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.to_owned())
}

/// A non-empty range of `length` bytes at `src_offset` in a macro call body that corresponds
/// to the range at `dst_offset` in the macro expansion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MappedTextRange {
    pub src_offset: u32,
    pub dst_offset: u32,
    pub length: u32,
}

impl MappedTextRange {
    /// # Panics
    ///
    /// Panics if `length` is zero.
    pub fn new(src_offset: u32, dst_offset: u32, length: u32) -> MappedTextRange {
        assert!(length > 0, "length should be grater than 0; got: {length}");
        MappedTextRange {
            src_offset,
            dst_offset,
            length,
        }
    }

    pub fn src_end_offset(&self) -> u32 {
        self.src_offset + self.length
    }

    pub fn dst_end_offset(&self) -> u32 {
        self.dst_offset + self.length
    }

    pub fn src_range(&self) -> TextRange {
        TextRange::new(
            TextSize::new(self.src_offset),
            TextSize::new(self.src_end_offset()),
        )
    }

    pub fn dst_range(&self) -> TextRange {
        TextRange::new(
            TextSize::new(self.dst_offset),
            TextSize::new(self.dst_end_offset()),
        )
    }

    pub fn src_shift_left(&self, delta: u32) -> MappedTextRange {
        MappedTextRange {
            src_offset: self.src_offset - delta,
            ..*self
        }
    }

    pub fn dst_shift_right(&self, delta: u32) -> MappedTextRange {
        MappedTextRange {
            dst_offset: self.dst_offset + delta,
            ..*self
        }
    }

    pub fn shift_right(&self, delta: u32) -> MappedTextRange {
        MappedTextRange {
            src_offset: self.src_offset + delta,
            dst_offset: self.dst_offset + delta,
            ..*self
        }
    }

    pub fn with_length(&self, length: u32) -> MappedTextRange {
        MappedTextRange::new(self.src_offset, self.dst_offset, length)
    }

    fn dst_intersection(&self, range: TextRange) -> Option<MappedTextRange> {
        let new_dst_start = self.dst_offset.max(range.start().raw());
        let new_dst_end = self.dst_end_offset().min(range.end().raw());
        (new_dst_start < new_dst_end).then(|| {
            let src_delta = new_dst_start - self.dst_offset;
            MappedTextRange::new(
                self.src_offset + src_delta,
                new_dst_start,
                new_dst_end - new_dst_start,
            )
        })
    }
}

/// Adds `range` to `ranges`, or merges it into the last range if they are adjacent in both the
/// source and the destination. Keeps range lists short.
pub fn merge_add(ranges: &mut Vec<MappedTextRange>, range: MappedTextRange) {
    if let Some(last) = ranges.last_mut()
        && last.src_end_offset() == range.src_offset
        && last.dst_end_offset() == range.dst_offset
    {
        last.length += range.length;
    } else {
        ranges.push(range);
    }
}

/// A text together with the mapping of its ranges to some source text.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct MappedText {
    pub text: String,
    pub ranges: RangeMap,
}

impl MappedText {
    pub const EMPTY: MappedText = MappedText {
        text: String::new(),
        ranges: RangeMap::EMPTY,
    };

    pub fn new(text: String, ranges: RangeMap) -> MappedText {
        MappedText { text, ranges }
    }

    /// `text` entirely mapped to the source text at `src_offset`.
    pub fn single(text: String, src_offset: u32) -> MappedText {
        if text.is_empty() {
            return MappedText::EMPTY;
        }
        let length = TextSize::of(&text).raw();
        MappedText {
            text,
            ranges: RangeMap::from_range(MappedTextRange::new(src_offset, 0, length)),
        }
    }
}

/// A builder of [`MappedText`].
#[derive(Debug, Clone, Default)]
pub struct MutableMappedText {
    sb: String,
    ranges: Vec<MappedTextRange>,
}

impl MutableMappedText {
    pub fn new(capacity: usize) -> MutableMappedText {
        MutableMappedText {
            sb: String::with_capacity(capacity),
            ranges: Vec::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.sb.len()
    }

    pub fn is_empty(&self) -> bool {
        self.sb.is_empty()
    }

    pub fn text(&self) -> &str {
        &self.sb
    }

    pub fn append_unmapped(&mut self, text: &str) {
        self.sb.push_str(text);
    }

    pub fn append_mapped(&mut self, text: &str, src_offset: u32) {
        if !text.is_empty() {
            merge_add(
                &mut self.ranges,
                MappedTextRange::new(
                    src_offset,
                    TextSize::of(&self.sb).raw(),
                    TextSize::of(text).raw(),
                ),
            );
            self.sb.push_str(text);
        }
    }

    pub fn to_mapped_text(&self) -> MappedText {
        MappedText::new(self.sb.clone(), RangeMap::new(self.ranges.clone()))
    }

    pub fn into_mapped_text(self) -> MappedText {
        MappedText::new(self.sb, RangeMap::new(self.ranges))
    }
}

impl std::fmt::Display for MutableMappedText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.sb)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn range(src: u32, dst: u32, len: u32) -> MappedTextRange {
        MappedTextRange::new(src, dst, len)
    }

    fn text_range(start: u32, end: u32) -> TextRange {
        TextRange::new(TextSize::new(start), TextSize::new(end))
    }

    #[test]
    fn maps_offsets_in_both_directions() {
        let map = RangeMap::new(vec![range(10, 0, 5), range(20, 5, 3)]);
        assert_eq!(
            map.map_offset_from_expansion_to_call_body(0, StickTo::Any),
            Some(10)
        );
        assert_eq!(
            map.map_offset_from_expansion_to_call_body(4, StickTo::Any),
            Some(14)
        );
        assert_eq!(
            map.map_offset_from_expansion_to_call_body(6, StickTo::Any),
            Some(21)
        );
        assert_eq!(
            map.map_offset_from_expansion_to_call_body(8, StickTo::Right),
            None
        );
        assert_eq!(
            map.map_offset_from_expansion_to_call_body(8, StickTo::Left),
            Some(23)
        );
        assert_eq!(
            map.map_offset_from_expansion_to_call_body(8, StickTo::Any),
            Some(23)
        );
        assert_eq!(
            map.map_offset_from_expansion_to_call_body(9, StickTo::Any),
            None
        );

        assert_eq!(map.map_offset_from_call_body_to_expansion(12), vec![2]);
        assert_eq!(
            map.map_offset_from_call_body_to_expansion(15),
            Vec::<u32>::new()
        );
        assert_eq!(map.map_offset_from_call_body_to_expansion(22), vec![7]);
    }

    #[test]
    fn stick_to_prefers_the_range_starting_at_the_offset() {
        let map = RangeMap::new(vec![range(10, 0, 5), range(30, 5, 3)]);
        assert_eq!(
            map.map_offset_from_expansion_to_call_body(5, StickTo::Right),
            Some(30)
        );
        assert_eq!(
            map.map_offset_from_expansion_to_call_body(5, StickTo::Any),
            Some(30)
        );
        // Both ranges cover offset 5 when sticking to the left, so it is ambiguous
        assert_eq!(
            map.map_offset_from_expansion_to_call_body(5, StickTo::Left),
            None
        );
    }

    #[test]
    fn call_body_offset_can_map_to_many_expansion_offsets() {
        let map = RangeMap::new(vec![range(0, 0, 3), range(0, 10, 3)]);
        assert_eq!(map.map_offset_from_call_body_to_expansion(1), vec![1, 11]);
        assert_eq!(
            map.map_offset_from_expansion_to_call_body(11, StickTo::Any),
            Some(1)
        );
    }

    #[test]
    fn maps_text_ranges() {
        let map = RangeMap::new(vec![range(10, 0, 5), range(20, 5, 3)]);
        assert_eq!(
            map.map_text_range_from_expansion_to_call_body(text_range(3, 7)),
            vec![range(13, 3, 2), range(20, 5, 2)]
        );
        assert!(
            map.map_text_range_from_expansion_to_call_body(text_range(8, 9))
                .is_empty()
        );
    }

    #[test]
    fn map_all_composes_maps() {
        // `outer` maps expansion text to the call body
        let outer = RangeMap::new(vec![range(100, 0, 10)]);
        // `inner` maps some other text into `outer`'s expansion
        let inner = RangeMap::new(vec![range(2, 0, 3), range(8, 3, 4)]);
        assert_eq!(
            outer.map_all(&inner),
            RangeMap::new(vec![range(102, 0, 3), range(108, 3, 2)])
        );
    }

    #[test]
    fn merge_add_merges_adjacent_ranges() {
        let mut ranges = Vec::new();
        merge_add(&mut ranges, range(0, 0, 2));
        merge_add(&mut ranges, range(2, 2, 3));
        merge_add(&mut ranges, range(6, 5, 1));
        merge_add(&mut ranges, range(7, 7, 1));
        assert_eq!(ranges, vec![range(0, 0, 5), range(6, 5, 1), range(7, 7, 1)]);
    }

    #[test]
    fn mutable_mapped_text() {
        let mut text = MutableMappedText::new(16);
        text.append_mapped("foo", 10);
        text.append_mapped("bar", 13);
        text.append_unmapped("!");
        text.append_mapped("", 30);
        text.append_mapped("baz", 20);
        let mapped = text.into_mapped_text();
        assert_eq!(mapped.text, "foobar!baz");
        assert_eq!(
            mapped.ranges,
            RangeMap::new(vec![range(10, 0, 6), range(20, 7, 3)])
        );
        assert_eq!(MappedText::single(String::new(), 5), MappedText::EMPTY);
        assert_eq!(
            MappedText::single("ab".into(), 5).ranges,
            RangeMap::from_range(range(5, 0, 2))
        );
    }

    #[test]
    fn binary_round_trip() {
        let map = RangeMap::new(vec![
            range(0, 0, 1),
            range(300, 70000, 191),
            range(5, 1, 1_000_000),
        ]);
        let mut bytes = Vec::new();
        map.write_to(&mut bytes).unwrap();
        assert_eq!(RangeMap::read_from(&mut bytes.as_slice()).unwrap(), map);

        let mut empty = Vec::new();
        RangeMap::EMPTY.write_to(&mut empty).unwrap();
        assert_eq!(empty, [0, 0, 0, 0]);
        assert_eq!(
            RangeMap::read_from(&mut empty.as_slice()).unwrap(),
            RangeMap::EMPTY
        );
    }
}
