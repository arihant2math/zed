//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/doc/psi/RsDocLine.kt

/// A line of a doc comment with its content range; everything before the content is the
/// prefix (decoration), everything after it the suffix. Offsets are byte offsets in `text`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RsDocLine<'a> {
    text: &'a str,
    start_offset: usize,
    end_offset: usize,
    content_start_offset: usize,
    content_end_offset: usize,
    pub is_last_line: bool,
    pub is_removed: bool,
}

impl<'a> RsDocLine<'a> {
    pub fn new(
        text: &'a str,
        start_offset: usize,
        end_offset: usize,
        is_last_line: bool,
    ) -> RsDocLine<'a> {
        RsDocLine {
            text,
            start_offset,
            end_offset,
            content_start_offset: start_offset,
            content_end_offset: end_offset,
            is_last_line,
            is_removed: false,
        }
    }

    pub fn start_offset(&self) -> usize {
        self.start_offset
    }

    pub fn end_offset(&self) -> usize {
        self.end_offset
    }

    pub fn content_start_offset(&self) -> usize {
        self.content_start_offset
    }

    pub fn content_end_offset(&self) -> usize {
        self.content_end_offset
    }

    pub fn prefix(&self) -> &'a str {
        &self.text[self.start_offset..self.content_start_offset]
    }

    pub fn content(&self) -> &'a str {
        &self.text[self.content_start_offset..self.content_end_offset]
    }

    pub fn suffix(&self) -> &'a str {
        &self.text[self.content_end_offset..self.end_offset]
    }

    pub fn has_prefix(&self) -> bool {
        self.start_offset != self.content_start_offset
    }

    pub fn has_content(&self) -> bool {
        self.content_start_offset != self.content_end_offset
    }

    pub fn has_suffix(&self) -> bool {
        self.content_end_offset != self.end_offset
    }

    pub fn content_length(&self) -> usize {
        self.content_end_offset - self.content_start_offset
    }

    pub fn remove_prefix(self, prefix: &str) -> RsDocLine<'a> {
        if self.content().starts_with(prefix) {
            RsDocLine {
                content_start_offset: self.content_start_offset + prefix.len(),
                ..self
            }
        } else {
            self
        }
    }

    pub fn remove_suffix(self, suffix: &str) -> RsDocLine<'a> {
        if self.content_length() < suffix.len() {
            return self;
        }
        if self.content().ends_with(suffix) {
            RsDocLine {
                content_end_offset: self.content_end_offset - suffix.len(),
                ..self
            }
        } else {
            self
        }
    }

    pub fn mark_removed(self) -> RsDocLine<'a> {
        RsDocLine {
            content_end_offset: self.content_start_offset,
            is_removed: true,
            ..self
        }
    }

    pub fn trim_start(self) -> RsDocLine<'a> {
        RsDocLine {
            content_start_offset: self.shift_forward_whitespace(),
            ..self
        }
    }

    pub fn count_start_whitespace(&self) -> usize {
        self.shift_forward_whitespace() - self.content_start_offset
    }

    fn shift_forward_whitespace(&self) -> usize {
        self.content_start_offset
            + self
                .content()
                .bytes()
                .take_while(|&b| b == b' ' || b == b'\t')
                .count()
    }

    pub fn substring(self, start_index: usize) -> RsDocLine<'a> {
        assert!(start_index <= self.content_length());
        RsDocLine {
            content_start_offset: self.content_start_offset + start_index,
            ..self
        }
    }

    pub fn split_lines(text: &'a str) -> impl Iterator<Item = RsDocLine<'a>> {
        let mut prev = Some(0);
        std::iter::from_fn(move || {
            let start = prev?;
            match text[start..].find('\n') {
                Some(index) => {
                    prev = Some(start + index + 1);
                    Some(RsDocLine::new(text, start, start + index, false))
                }
                None => {
                    prev = None;
                    Some(RsDocLine::new(text, start, text.len(), true))
                }
            }
        })
    }
}
