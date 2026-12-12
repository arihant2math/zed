//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/commenter/RsCommenter.kt

use rover_base::text::{TextRange, TextSize};
use rover_core::psi::rs_file::RsFileBase;
use rover_db::RoverDb;
use rover_db::edit::Document;
use rover_syntax::doc_syntax::RsDocKind;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::red::SyntaxToken;

const LINE_COMMENT_PREFIX: &str = "//";
const BLOCK_COMMENT_PREFIX: &str = "/*";
const BLOCK_COMMENT_SUFFIX: &str = "*/";

fn line_prefixes() -> [&'static str; 3] {
    [
        RsDocKind::OuterEol.prefix(),
        RsDocKind::InnerEol.prefix(),
        LINE_COMMENT_PREFIX,
    ]
}

fn shift_forward(text: &str, offset: usize, chars: &[u8]) -> usize {
    text.as_bytes()[offset.min(text.len())..]
        .iter()
        .position(|b| !chars.contains(b))
        .map_or(text.len(), |i| offset + i)
}

/// Returns the index of the last byte at or before `offset` that is not in `chars`, or `None`.
fn shift_backward(text: &str, offset: usize, chars: &[u8]) -> Option<usize> {
    text.as_bytes()[..(offset + 1).min(text.len())]
        .iter()
        .rposition(|b| !chars.contains(b))
}

fn offset(index: usize) -> TextSize {
    TextSize::try_from(index).expect("invariant: document offsets fit in u32")
}

fn block_comment_range_in(
    text: &str,
    selection_start: TextSize,
    selection_end: TextSize,
    prefix: &str,
    suffix: &str,
) -> Option<TextRange> {
    const SKIPPED: &[u8] = b" \t\n";
    let start = shift_forward(text, usize::from(selection_start), SKIPPED);
    let end = match usize::from(selection_end).checked_sub(1) {
        Some(last) if last >= text.len() => last + 1,
        Some(last) => shift_backward(text, last, SKIPPED).map_or(0, |i| i + 1),
        None => 0,
    };
    let end = end.max(start);

    let suffix_start = end.checked_sub(suffix.len())?;
    let matches =
        |offset: usize, s: &str| text.get(offset..).is_some_and(|rest| rest.starts_with(s));
    (matches(suffix_start, suffix) && matches(start, prefix))
        .then(|| TextRange::new(offset(start), offset(end)))
}

fn region_matches(document: &Document, offset: TextSize, prefix: &str) -> bool {
    document
        .text()
        .get(usize::from(offset)..)
        .is_some_and(|rest| rest.starts_with(prefix))
}

/// The state of a commenting action, `CommentHolder`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CommentHolder {
    pub file: RsFileBase,
}

impl CommentHolder {
    pub fn new(file: RsFileBase) -> CommentHolder {
        CommentHolder { file }
    }

    /// The `LINE_COMMENT_ADD_SPACE` option, which Rust enables by default.
    pub fn use_space_after_line_comment(&self, _db: &RoverDb) -> bool {
        true
    }
}

/// The commenter of Rust files, which comments lines and blocks itself, as IntelliJ's
/// `SelfManagingCommenter<CommentHolder>`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct RsCommenter;

impl RsCommenter {
    /// Acts like there are no doc comments, these are handled in `RsEnterInLineCommentHandler`.
    pub fn is_documentation_comment(&self, _element: Option<&SyntaxToken>) -> bool {
        false
    }

    pub fn documentation_comment_token_type(&self) -> Option<SyntaxKind> {
        None
    }

    pub fn documentation_comment_line_prefix(&self) -> Option<&'static str> {
        None
    }

    pub fn documentation_comment_prefix(&self) -> Option<&'static str> {
        None
    }

    pub fn documentation_comment_suffix(&self) -> Option<&'static str> {
        None
    }

    pub fn line_comment_token_type(&self) -> Option<SyntaxKind> {
        None
    }

    pub fn block_comment_token_type(&self) -> SyntaxKind {
        SyntaxKind::BLOCK_COMMENT
    }

    pub fn line_comment_prefix(&self) -> &'static str {
        LINE_COMMENT_PREFIX
    }

    pub fn block_comment_prefix(&self) -> &'static str {
        BLOCK_COMMENT_PREFIX
    }

    pub fn block_comment_suffix(&self) -> &'static str {
        BLOCK_COMMENT_SUFFIX
    }

    pub fn commented_block_comment_prefix(&self) -> &'static str {
        "*//*"
    }

    pub fn commented_block_comment_suffix(&self) -> &'static str {
        "*//*"
    }

    pub fn block_comment_prefix_at(
        &self,
        _selection_start: TextSize,
        _document: &Document,
        _data: &CommentHolder,
    ) -> &'static str {
        self.block_comment_prefix()
    }

    pub fn block_comment_suffix_at(
        &self,
        _selection_end: TextSize,
        _document: &Document,
        _data: &CommentHolder,
    ) -> &'static str {
        self.block_comment_suffix()
    }

    pub fn block_comment_range(
        &self,
        selection_start: TextSize,
        selection_end: TextSize,
        document: &Document,
        _data: &CommentHolder,
    ) -> Option<TextRange> {
        block_comment_range_in(
            document.text(),
            selection_start,
            selection_end,
            self.block_comment_prefix(),
            self.block_comment_suffix(),
        )
    }

    pub fn insert_block_comment(
        &self,
        start_offset: TextSize,
        end_offset: TextSize,
        document: &mut Document,
        _data: Option<&CommentHolder>,
    ) -> TextRange {
        let prefix = self.block_comment_prefix();
        let suffix = self.block_comment_suffix();
        document
            .insert_string(start_offset, prefix)
            .expect("invariant: the start offset is within the document");
        document
            .insert_string(end_offset + TextSize::of(prefix), suffix)
            .expect("invariant: the end offset is within the document");
        TextRange::new(
            start_offset,
            end_offset + TextSize::of(prefix) + TextSize::of(suffix),
        )
    }

    pub fn uncomment_block_comment(
        &self,
        start_offset: TextSize,
        end_offset: TextSize,
        document: &mut Document,
        _data: Option<&CommentHolder>,
    ) {
        let prefix = self.block_comment_prefix();
        let suffix = self.block_comment_suffix();
        document
            .delete_string(TextRange::new(
                end_offset - TextSize::of(suffix),
                end_offset,
            ))
            .expect("invariant: the block comment suffix is within the document");
        document
            .delete_string(TextRange::at(start_offset, TextSize::of(prefix)))
            .expect("invariant: the block comment prefix is within the document");
    }

    pub fn is_line_commented(
        &self,
        _line: u32,
        offset: TextSize,
        document: &Document,
        _data: &CommentHolder,
    ) -> bool {
        line_prefixes()
            .iter()
            .any(|prefix| region_matches(document, offset, prefix))
    }

    pub fn comment_line(
        &self,
        db: &RoverDb,
        _line: u32,
        offset: TextSize,
        document: &mut Document,
        data: &CommentHolder,
    ) {
        let add_space = data.use_space_after_line_comment(db);
        let comment = if add_space { "// " } else { "//" };
        document
            .insert_string(offset, comment)
            .expect("invariant: the offset is within the document");
    }

    pub fn uncomment_line(
        &self,
        db: &RoverDb,
        _line: u32,
        offset: TextSize,
        document: &mut Document,
        data: &CommentHolder,
    ) {
        let Some(prefix_len) = line_prefixes()
            .iter()
            .find(|prefix| region_matches(document, offset, prefix))
            .map(|prefix| TextSize::of(prefix))
        else {
            return;
        };
        let has_space = data.use_space_after_line_comment(db)
            && region_matches(document, offset + prefix_len, " ");
        let len = prefix_len + TextSize::new(u32::from(has_space));
        document
            .delete_string(TextRange::at(offset, len))
            .expect("invariant: the prefix is within the document");
    }

    pub fn comment_prefix(
        &self,
        _line: u32,
        _document: &Document,
        _data: &CommentHolder,
    ) -> &'static str {
        self.line_comment_prefix()
    }

    pub fn create_block_commenting_state(
        &self,
        _selection_start: TextSize,
        _selection_end: TextSize,
        _document: &Document,
        file: &RsFileBase,
    ) -> CommentHolder {
        CommentHolder::new(file.clone())
    }

    pub fn create_line_commenting_state(
        &self,
        _start_line: u32,
        _end_line: u32,
        _document: &Document,
        file: &RsFileBase,
    ) -> CommentHolder {
        CommentHolder::new(file.clone())
    }
}

#[cfg(test)]
mod tests {
    use rover_base::ids::FileId;

    use super::*;

    fn document(text: &str) -> Document {
        Document::new(FileId(0), text)
    }

    fn range(start: u32, end: u32) -> TextRange {
        TextRange::new(TextSize::new(start), TextSize::new(end))
    }

    #[test]
    fn block_comment_range_skips_whitespace() {
        let text = "  /* a */ 
";
        let find = |start, end| {
            block_comment_range_in(text, TextSize::new(start), TextSize::new(end), "/*", "*/")
        };
        assert_eq!(find(0, 11), Some(range(2, 9)));
        assert_eq!(find(0, 5), None);
    }

    #[test]
    fn insert_and_uncomment_block_comment() {
        let mut doc = document("a b c");
        let inserted =
            RsCommenter.insert_block_comment(TextSize::new(2), TextSize::new(3), &mut doc, None);
        assert_eq!(doc.text(), "a /*b*/ c");
        assert_eq!(inserted, range(2, 7));
        RsCommenter.uncomment_block_comment(inserted.start(), inserted.end(), &mut doc, None);
        assert_eq!(doc.text(), "a b c");
    }
}
