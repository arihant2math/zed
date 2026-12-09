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

    pub fn use_space_after_line_comment(&self, db: &RoverDb) -> bool {
        todo!()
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
        data: &CommentHolder,
    ) -> Option<TextRange> {
        todo!()
    }

    pub fn insert_block_comment(
        &self,
        start_offset: TextSize,
        end_offset: TextSize,
        document: &mut Document,
        data: Option<&CommentHolder>,
    ) -> TextRange {
        todo!()
    }

    pub fn uncomment_block_comment(
        &self,
        start_offset: TextSize,
        end_offset: TextSize,
        document: &mut Document,
        data: Option<&CommentHolder>,
    ) {
        todo!()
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
