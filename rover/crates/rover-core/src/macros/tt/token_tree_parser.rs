//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/tt/TokenTreeParser.kt

use rover_syntax::builder::PsiBuilder;
use rover_syntax::generated::SyntaxKind::{self, *};
use rover_syntax::green::RawSyntaxKind;
use rover_syntax::literal::MacroBraces;
use rover_syntax::parser::rust_parser_util::parse_float_literal;
use rover_syntax::token_set::TokenSet;
use rover_syntax::token_type::{RS_COMMENTS, RS_IDENTIFIER_TOKENS, RS_LITERALS, token_set_of};
use smol_str::SmolStr;

use super::mapped_subtree::{DelimiterPart, MappedSubtree, TokenMap, TokenMetadata};
use super::token_tree::{
    Delimiter, Ident, Leaf, Literal, Punct, Spacing, Subtree, TokenId, TokenTree,
};

pub trait TokenTreeParserExt {
    /// Parses the remaining tokens into a [`Subtree`]. Text offsets of the tokens are shifted by
    /// `text_offset` and token ids start at `id_offset`.
    fn parse_subtree(&mut self, text_offset: u32, id_offset: TokenId) -> MappedSubtree;
}

impl TokenTreeParserExt for PsiBuilder {
    fn parse_subtree(&mut self, text_offset: u32, id_offset: TokenId) -> MappedSubtree {
        TokenTreeParser::new(self, text_offset, id_offset).parse()
    }
}

const PROC_MACRO_IDENTIFIER_TOKENS: TokenSet =
    RS_IDENTIFIER_TOKENS.union(token_set_of(&[UNDERSCORE]));

const NEXT_TOKEN_ALONE_SET: TokenSet =
    token_set_of(&[WHITE_SPACE, LBRACK, LBRACE, LPAREN, QUOTE_IDENTIFIER])
        .union(RS_COMMENTS)
        .union(RS_LITERALS)
        .union(PROC_MACRO_IDENTIFIER_TOKENS);

const WHITESPACE_OR_COMMENTS: TokenSet = token_set_of(&[WHITE_SPACE]).union(RS_COMMENTS);

struct TokenTreeParser<'a> {
    lexer: &'a mut PsiBuilder,
    text_offset: u32,
    id_offset: TokenId,
    token_map: Vec<TokenMetadata>,
}

fn is_in(set: TokenSet, kind: Option<RawSyntaxKind>) -> bool {
    kind.is_some_and(|kind| set.contains(kind))
}

impl<'a> TokenTreeParser<'a> {
    fn new(lexer: &'a mut PsiBuilder, text_offset: u32, id_offset: TokenId) -> TokenTreeParser<'a> {
        TokenTreeParser {
            lexer,
            text_offset,
            id_offset,
            token_map: Vec::new(),
        }
    }

    fn parse(mut self) -> MappedSubtree {
        let mut result = Vec::new();

        while let Some(token_type) = self.lexer.token_type() {
            let offset = self.lexer.current_offset().raw();
            self.parse_token(offset, token_type, &mut result);
        }

        let token_map = TokenMap::new(self.token_map);
        if let [TokenTree::Subtree(_)] = result.as_slice() {
            let Some(TokenTree::Subtree(subtree)) = result.pop() else {
                unreachable!()
            };
            return MappedSubtree::new(subtree, token_map);
        }
        MappedSubtree::new(Subtree::new(None, result), token_map)
    }

    fn parse_token(&mut self, offset: u32, token_type: RawSyntaxKind, result: &mut Vec<TokenTree>) {
        let delim_kind = SyntaxKind::from_raw(token_type).and_then(MacroBraces::from_open_token);
        match delim_kind {
            Some(delim_kind) => self.parse_subtree(offset, delim_kind, result),
            None => self.parse_leaf(offset, token_type, result),
        }
    }

    fn parse_subtree(&mut self, offset: u32, delim_kind: MacroBraces, result: &mut Vec<TokenTree>) {
        let right_trivia = self.next_whitespace_or_comment_text(true);
        let delim_leaf = Delimiter {
            id: self.alloc_delim_id(offset, right_trivia, delim_kind),
            kind: delim_kind,
        };
        let mut subtree_result = Vec::new();

        self.lexer.advance_lexer();

        loop {
            let Some(token_type) = self.lexer.token_type() else {
                let open_char = open_char(delim_kind);
                let punct = self.punct(open_char, Spacing::Alone, offset, SmolStr::default());
                result.push(punct);
                result.append(&mut subtree_result);
                return;
            };

            if token_type == delim_kind.close_token().raw() {
                break;
            }

            let current_offset = self.lexer.current_offset().raw();
            self.parse_token(current_offset, token_type, &mut subtree_result);
        }

        let close_offset = self.lexer.current_offset().raw();
        let right_trivia = self.next_whitespace_or_comment_text(true);
        self.close_delim(delim_leaf.id, close_offset, right_trivia);

        result.push(TokenTree::Subtree(Subtree::new(
            Some(delim_leaf),
            subtree_result,
        )));
        self.lexer.advance_lexer();
    }

    fn parse_leaf(&mut self, offset: u32, token_type: RawSyntaxKind, result: &mut Vec<TokenTree>) {
        let mut should_advance_lexer = true;
        let token_text = SmolStr::new(self.lexer.token_text().unwrap_or_default());
        match SyntaxKind::from_raw(token_type) {
            Some(INTEGER_LITERAL) => {
                let last_marker = self.lexer.latest_done_marker();
                let text = if parse_float_literal(self.lexer, 0) {
                    should_advance_lexer = false;
                    match self.lexer.latest_done_marker() {
                        Some(float_marker) if Some(float_marker) != last_marker => {
                            let start = float_marker.start_offset(self.lexer).raw() as usize;
                            let end = float_marker.end_offset(self.lexer).raw() as usize;
                            SmolStr::new(&self.lexer.original_text()[start..end])
                        }
                        _ => token_text,
                    }
                } else {
                    token_text
                };
                let right_trivia = self.next_whitespace_or_comment_text(should_advance_lexer);
                let lit = self.lit(text, offset, right_trivia);
                result.push(lit);
            }
            _ if RS_LITERALS.contains(token_type) => {
                let right_trivia = self.next_whitespace_or_comment_text(true);
                result.push(self.lit(token_text, offset, right_trivia));
            }
            _ if PROC_MACRO_IDENTIFIER_TOKENS.contains(token_type) => {
                let right_trivia = self.next_whitespace_or_comment_text(true);
                result.push(self.ident(token_text, offset, right_trivia));
            }
            Some(QUOTE_IDENTIFIER) => {
                let mut chars = token_text.chars();
                let quote = chars.next().unwrap_or('\'');
                let name = SmolStr::new(chars.as_str());
                result.push(self.punct(quote, Spacing::Joint, offset, SmolStr::default()));
                let right_trivia = self.next_whitespace_or_comment_text(true);
                let name_offset = offset + quote.len_utf8() as u32;
                result.push(self.ident(name, name_offset, right_trivia));
            }
            _ => {
                let mut chars = token_text.char_indices().peekable();
                while let Some((i, char)) = chars.next() {
                    let is_last_char = chars.peek().is_none();
                    let (spacing, right_trivia) = if !is_last_char {
                        (Spacing::Joint, SmolStr::default())
                    } else {
                        match self.lexer.raw_lookup(1) {
                            // The last token is always alone
                            None => (Spacing::Alone, SmolStr::default()),
                            next if is_in(NEXT_TOKEN_ALONE_SET, next) => {
                                (Spacing::Alone, self.next_whitespace_or_comment_text(true))
                            }
                            _ => (Spacing::Joint, SmolStr::default()),
                        }
                    };
                    let punct = self.punct(char, spacing, offset + i as u32, right_trivia);
                    result.push(punct);
                }
            }
        }
        if should_advance_lexer {
            self.lexer.advance_lexer();
        }
    }

    fn ident(&mut self, text: SmolStr, start_offset: u32, right_trivia: SmolStr) -> TokenTree {
        let leaf = Leaf::Ident(Ident {
            text,
            id: self.next_id(),
        });
        self.write_meta(start_offset, right_trivia, leaf.clone());
        TokenTree::Leaf(leaf)
    }

    fn lit(&mut self, text: SmolStr, start_offset: u32, right_trivia: SmolStr) -> TokenTree {
        let leaf = Leaf::Literal(Literal {
            text,
            id: self.next_id(),
        });
        self.write_meta(start_offset, right_trivia, leaf.clone());
        TokenTree::Leaf(leaf)
    }

    fn punct(
        &mut self,
        char: char,
        spacing: Spacing,
        start_offset: u32,
        right_trivia: SmolStr,
    ) -> TokenTree {
        let leaf = Leaf::Punct(Punct {
            char,
            spacing,
            id: self.next_id(),
        });
        self.write_meta(start_offset, right_trivia, leaf.clone());
        TokenTree::Leaf(leaf)
    }

    fn next_id(&self) -> TokenId {
        self.id_offset + self.token_map.len() as TokenId
    }

    fn write_meta(&mut self, start_offset: u32, right_trivia: SmolStr, leaf: Leaf) {
        debug_assert_eq!(self.next_id(), leaf.id());
        self.token_map.push(TokenMetadata::Token {
            start_offset: self.text_offset + start_offset,
            right_trivia,
            origin: leaf,
        });
    }

    fn alloc_delim_id(
        &mut self,
        open_offset: u32,
        right_trivia: SmolStr,
        delim_kind: MacroBraces,
    ) -> TokenId {
        let id = self.next_id();
        let open = DelimiterPart {
            start_offset: self.text_offset + open_offset,
            right_trivia,
        };
        self.token_map.push(TokenMetadata::Delimiter {
            open,
            close: None,
            origin_kind: delim_kind,
        });
        id
    }

    fn close_delim(&mut self, token_id: TokenId, close_offset: u32, right_trivia: SmolStr) {
        let index = (token_id - self.id_offset) as usize;
        if let Some(TokenMetadata::Delimiter { close, .. }) = self.token_map.get_mut(index) {
            *close = Some(DelimiterPart {
                start_offset: self.text_offset + close_offset,
                right_trivia,
            });
        }
    }

    fn next_whitespace_or_comment_text(&self, start_from_next_token: bool) -> SmolStr {
        let start = i32::from(start_from_next_token);
        let mut counter = start;
        while is_in(WHITESPACE_OR_COMMENTS, self.lexer.raw_lookup(counter)) {
            counter += 1;
        }
        if counter == start {
            return SmolStr::default();
        }
        let start_offset = self.lexer.raw_token_type_start(start) as usize;
        let end_offset = self.lexer.raw_token_type_start(counter) as usize;
        SmolStr::new(&self.lexer.original_text()[start_offset..end_offset])
    }
}

fn open_char(kind: MacroBraces) -> char {
    match kind {
        MacroBraces::Parens => '(',
        MacroBraces::Bracks => '[',
        MacroBraces::Braces => '{',
    }
}
