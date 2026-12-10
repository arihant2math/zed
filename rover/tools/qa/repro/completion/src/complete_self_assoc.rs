pub struct Range {
    start: usize,
    end: usize,
}

impl Range {
    pub(crate) fn raw(start: usize, end: usize) -> Self {
        Range { start, end }
    }
}

impl From<std::ops::RangeFrom<usize>> for Range {
    fn from(range: std::ops::RangeFrom<usize>) -> Self {
        Self::$0(range.start, usize::MAX)
    }
}
