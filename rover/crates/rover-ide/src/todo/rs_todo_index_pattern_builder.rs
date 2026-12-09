//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/todo/RsTodoIndexPatternBuilder.kt

use rover_core::psi::rs_file::RsFile;
use rover_syntax::generated::SyntaxKind::{self, INNER_EOL_DOC_COMMENT, OUTER_EOL_DOC_COMMENT};
use rover_syntax::lexer::RsLexer;
use rover_syntax::token_set::TokenSet;
use rover_syntax::token_type::{
    RS_BLOCK_COMMENTS, RS_COMMENTS, RS_DOC_COMMENTS, RS_REGULAR_COMMENTS,
};

/// Tells the TODO indexer how to find and strip comments in a file.
pub trait IndexPatternBuilder {
    fn indexing_lexer<'a>(&self, file: &RsFile, text: &'a str) -> Option<RsLexer<'a>>;

    fn comment_token_set(&self, file: &RsFile) -> Option<TokenSet>;

    /// The length of the comment prefix that precedes the commented text.
    fn comment_start_delta(&self, token_type: Option<SyntaxKind>) -> usize;

    /// The length of the comment suffix that follows the commented text.
    fn comment_end_delta(&self, token_type: Option<SyntaxKind>) -> usize;

    /// The characters that may start a continuation line of a multi-line comment.
    fn chars_allowed_in_continuation_prefix(&self, token_type: SyntaxKind) -> &'static str;
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct RsTodoIndexPatternBuilder;

impl IndexPatternBuilder for RsTodoIndexPatternBuilder {
    fn indexing_lexer<'a>(&self, _file: &RsFile, text: &'a str) -> Option<RsLexer<'a>> {
        Some(RsLexer::new(text))
    }

    fn comment_token_set(&self, _file: &RsFile) -> Option<TokenSet> {
        Some(RS_COMMENTS)
    }

    fn comment_start_delta(&self, token_type: Option<SyntaxKind>) -> usize {
        match token_type {
            Some(kind) if RS_REGULAR_COMMENTS.contains(kind.raw()) => 2,
            Some(kind) if RS_DOC_COMMENTS.contains(kind.raw()) => 3,
            _ => 0,
        }
    }

    fn comment_end_delta(&self, token_type: Option<SyntaxKind>) -> usize {
        match token_type {
            Some(kind) if RS_BLOCK_COMMENTS.contains(kind.raw()) => 2,
            _ => 0,
        }
    }

    fn chars_allowed_in_continuation_prefix(&self, token_type: SyntaxKind) -> &'static str {
        match token_type {
            INNER_EOL_DOC_COMMENT => "/!",
            OUTER_EOL_DOC_COMMENT => "/",
            kind if RS_BLOCK_COMMENTS.contains(kind.raw()) => "*",
            _ => "",
        }
    }
}
