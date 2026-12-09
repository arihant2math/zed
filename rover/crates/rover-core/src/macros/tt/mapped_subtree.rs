//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/tt/MappedSubtree.kt

use rover_base::text::TextSize;
use rover_syntax::literal::MacroBraces;
use smol_str::SmolStr;

use super::token_tree::{Delimiter, Leaf, Punct, Spacing, Subtree, TokenId, TokenTree};
use crate::macros::range_map::{MappedTextRange, RangeMap, merge_add};

/// A [`Subtree`] together with the source positions of its tokens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MappedSubtree {
    pub subtree: Subtree,
    pub token_map: TokenMap,
}

/// Source positions of tokens, indexed by [`TokenId`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TokenMap {
    pub map: Vec<TokenMetadata>,
}

impl TokenMap {
    pub fn new(map: Vec<TokenMetadata>) -> TokenMap {
        TokenMap { map }
    }

    pub fn get(&self, id: TokenId) -> Option<&TokenMetadata> {
        usize::try_from(id).ok().and_then(|id| self.map.get(id))
    }

    pub fn merge(&self, other: &TokenMap) -> TokenMap {
        let mut map = Vec::with_capacity(self.map.len() + other.map.len());
        map.extend_from_slice(&self.map);
        map.extend_from_slice(&other.map);
        TokenMap { map }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenMetadata {
    Token {
        start_offset: u32,
        right_trivia: SmolStr,
        origin: Leaf,
    },
    Delimiter {
        open: DelimiterPart,
        close: Option<DelimiterPart>,
        origin_kind: MacroBraces,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DelimiterPart {
    pub start_offset: u32,
    pub right_trivia: SmolStr,
}

impl MappedSubtree {
    pub fn new(subtree: Subtree, token_map: TokenMap) -> MappedSubtree {
        MappedSubtree { subtree, token_map }
    }

    /// Renders the subtree to text, mapping every token that has a source position back to it.
    pub fn to_mapped_text(&self) -> (String, RangeMap) {
        let recovered_subtree = SubtreeIdRecovery::new(&self.token_map).recover(&self.subtree);
        SubtreeTextBuilder::new(&self.token_map).into_text(&recovered_subtree)
    }
}

struct SubtreeTextBuilder<'a> {
    token_map: &'a TokenMap,
    sb: String,
    ranges: Vec<MappedTextRange>,
}

#[derive(Clone, Copy)]
enum DelimiterBracePart {
    Open,
    Close,
}

impl<'a> SubtreeTextBuilder<'a> {
    fn new(token_map: &'a TokenMap) -> SubtreeTextBuilder<'a> {
        SubtreeTextBuilder {
            token_map,
            sb: String::new(),
            ranges: Vec::new(),
        }
    }

    fn into_text(mut self, subtree: &Subtree) -> (String, RangeMap) {
        self.append_subtree(subtree, true);
        (self.sb, RangeMap::new(self.ranges))
    }

    fn len(&self) -> u32 {
        TextSize::of(&self.sb).raw()
    }

    fn append_subtree(&mut self, subtree: &Subtree, is_root_subtree: bool) {
        if let Some(delimiter) = subtree.delimiter {
            self.append_delimiter_part(delimiter, DelimiterBracePart::Open);
        }
        let mut token_trees = subtree.token_trees.iter().peekable();
        while let Some(token_tree) = token_trees.next() {
            match token_tree {
                TokenTree::Leaf(leaf) => self.append_leaf(
                    leaf,
                    token_trees.peek().copied(),
                    is_root_subtree || subtree.delimiter.is_some(),
                ),
                TokenTree::Subtree(subtree) => self.append_subtree(subtree, false),
            }
        }
        if let Some(delimiter) = subtree.delimiter {
            self.append_delimiter_part(delimiter, DelimiterBracePart::Close);
        }
    }

    fn append_leaf(
        &mut self,
        leaf: &Leaf,
        next_token_tree: Option<&TokenTree>,
        has_delimiter: bool,
    ) {
        let char_buf;
        let (text, spacing) = match leaf {
            Leaf::Literal(it) => (it.text.as_str(), Spacing::Alone),
            Leaf::Ident(it) => (it.text.as_str(), Spacing::Alone),
            Leaf::Punct(it) => {
                char_buf = it.char.to_string();
                (char_buf.as_str(), it.spacing)
            }
        };
        let id = leaf.id();

        let right_trivia = match self.token_map.get(id) {
            Some(TokenMetadata::Token {
                start_offset,
                right_trivia,
                origin,
            }) if origin == leaf => {
                let length = TextSize::of(text).raw() + TextSize::of(right_trivia).raw();
                let range = MappedTextRange::new(*start_offset, self.len(), length);
                merge_add(&mut self.ranges, range);
                Some(right_trivia)
            }
            _ => None,
        };
        self.sb.push_str(text);
        match right_trivia {
            Some(right_trivia) => {
                self.sb.push_str(right_trivia);
                let can_omit_space = match next_token_tree {
                    // `let x = 0;` - don't add space between `0` and `;` since they are adjacent.
                    // Note that ids are negative for tokens generated from a macro def body
                    Some(TokenTree::Leaf(next)) => id >= 0 && id + 1 == next.id(),
                    // `func()` - don't add space before `(`
                    Some(TokenTree::Subtree(_)) => true,
                    // `func(1)` - don't add space after `1`
                    None => has_delimiter,
                };
                if right_trivia.is_empty() && spacing == Spacing::Alone && !can_omit_space {
                    self.sb.push(' ');
                }
            }
            None => {
                if spacing == Spacing::Alone {
                    self.sb.push(' ');
                }
            }
        }
    }

    fn append_delimiter_part(&mut self, delimiter: Delimiter, part: DelimiterBracePart) {
        let meta = match self.token_map.get(delimiter.id) {
            Some(TokenMetadata::Delimiter { open, close, .. }) => match part {
                DelimiterBracePart::Open => Some(open),
                DelimiterBracePart::Close => close.as_ref(),
            },
            _ => None,
        };
        if let Some(meta) = meta {
            let length = 1 + TextSize::of(&meta.right_trivia).raw();
            let range = MappedTextRange::new(meta.start_offset, self.len(), length);
            merge_add(&mut self.ranges, range);
        }
        self.sb.push_str(match part {
            DelimiterBracePart::Open => delimiter.kind.open_text(),
            DelimiterBracePart::Close => delimiter.kind.close_text(),
        });
        if let Some(meta) = meta {
            self.sb.push_str(&meta.right_trivia);
        }
    }
}

/// Real procedural macros tend to discard spans (token ids) of [`Leaf::Punct`] tokens and
/// subtree [`Delimiter`]s. This routine tries to recover them using a simple heuristic: if a
/// token without a mapping (with id == -1) follows a token *with* a mapping, then it most likely
/// should be mapped with the next token in the source. The only thing to check is that its type
/// and text are equal to the token in the source.
struct SubtreeIdRecovery<'a> {
    token_map: &'a TokenMap,
    previous_leaf_id: TokenId,
}

impl<'a> SubtreeIdRecovery<'a> {
    fn new(token_map: &'a TokenMap) -> SubtreeIdRecovery<'a> {
        SubtreeIdRecovery {
            token_map,
            previous_leaf_id: -1,
        }
    }

    fn recover(mut self, subtree: &Subtree) -> Subtree {
        self.process_subtree(subtree)
    }

    fn process_subtree(&mut self, subtree: &Subtree) -> Subtree {
        let adjusted_delimiter = subtree.delimiter.map(|it| self.process_delimiter(it));
        if let Some(delimiter) = adjusted_delimiter {
            self.previous_leaf_id = delimiter.id;
        }
        let adjusted_token_trees = subtree
            .token_trees
            .iter()
            .map(|token_tree| match token_tree {
                TokenTree::Leaf(leaf) => {
                    let new_leaf = match leaf {
                        Leaf::Punct(punct) => self.process_leaf(*punct),
                        _ => leaf.clone(),
                    };
                    self.previous_leaf_id = new_leaf.id();
                    TokenTree::Leaf(new_leaf)
                }
                TokenTree::Subtree(subtree) => TokenTree::Subtree(self.process_subtree(subtree)),
            })
            .collect();
        Subtree::new(adjusted_delimiter, adjusted_token_trees)
    }

    fn process_leaf(&self, leaf: Punct) -> Leaf {
        if leaf.id != -1 || self.previous_leaf_id == -1 {
            return Leaf::Punct(leaf);
        }
        let recovered_id = self.previous_leaf_id + 1;
        let new_leaf = Leaf::Punct(Punct {
            id: recovered_id,
            ..leaf
        });
        match self.token_map.get(recovered_id) {
            Some(TokenMetadata::Token { origin, .. }) if *origin == new_leaf => new_leaf,
            _ => Leaf::Punct(leaf),
        }
    }

    fn process_delimiter(&self, delimiter: Delimiter) -> Delimiter {
        if delimiter.id != -1 || self.previous_leaf_id == -1 {
            return delimiter;
        }
        let recovered_id = self.previous_leaf_id + 1;
        match self.token_map.get(recovered_id) {
            Some(TokenMetadata::Delimiter { origin_kind, .. })
                if *origin_kind == delimiter.kind =>
            {
                Delimiter {
                    id: recovered_id,
                    ..delimiter
                }
            }
            _ => delimiter,
        }
    }
}
