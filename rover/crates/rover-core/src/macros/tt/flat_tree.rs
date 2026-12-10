//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/tt/FlatTree.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/tt/FlatTreeJsonSerializer.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/tt/FlatTreeJsonDeserializer.kt

use std::collections::VecDeque;

use rover_syntax::generated::SyntaxKind::*;
use rover_syntax::lexer::lex;
use rover_syntax::literal::{LiteralOffsets, MacroBraces, offsets_for_number, offsets_for_text};
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};
use smol_str::SmolStr;

use super::token_tree::{
    Delimiter, Ident, Leaf, Literal, Punct, Spacing, Subtree, TokenId, TokenTree,
};
use crate::macros::proc::ProMacroExpanderVersion;

/// The flat representation of a [`Subtree`] used by the proc macro server protocol.
///
/// The JSON form matches `proc_macro_api::msg::flat::FlatTree` of rust-analyzer's
/// `proc-macro-srv`: every array holds `u32`s, token ids `-1` are written as `4294967295`.
///
/// See <https://github.com/rust-analyzer/rust-analyzer/blob/3e4ac8a2c9136052/crates/proc_macro_api/src/msg/flat.rs>
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlatTree {
    #[serde(default)]
    pub subtree: Vec<u32>,
    #[serde(default)]
    pub literal: Vec<u32>,
    #[serde(default)]
    pub punct: Vec<u32>,
    #[serde(default)]
    pub ident: Vec<u32>,
    #[serde(default)]
    pub token_tree: Vec<u32>,
    #[serde(default)]
    pub text: Vec<String>,
}

/// A [`FlatTree`] that does not describe a well-formed token tree.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InvalidFlatTree {
    #[error("token tree index {0} is out of bounds")]
    OutOfBounds(usize),
    #[error("unknown spacing {0}")]
    UnknownSpacing(u32),
    #[error("unknown delimiter kind {0}")]
    UnknownDelimiterKind(u32),
    #[error("invalid punct char {0}")]
    InvalidChar(u32),
    #[error("subtree {0} is referenced more than once or out of order")]
    InvalidSubtreeReference(usize),
    #[error("the tree has no root subtree")]
    NoRoot,
}

/// Converts the [`TokenId`]s of a [`Subtree`] to the spans of a [`FlatTree`].
pub trait SpanWriter {
    /// The span of a leaf or of the open delimiter of a subtree.
    fn write_span(&mut self, id: TokenId) -> u32;

    /// The span of the close delimiter of a subtree whose open delimiter has the id `id`.
    fn write_close_span(&mut self, id: TokenId) -> u32;
}

/// Converts the spans of a [`FlatTree`] back to [`TokenId`]s.
pub trait SpanReader {
    fn read_span(&self, span: u32) -> TokenId;
}

/// The token id span mode of the proc macro server: the spans are the token ids themselves.
#[derive(Debug, Clone, Copy, Default)]
pub struct TokenIdSpans;

impl SpanWriter for TokenIdSpans {
    fn write_span(&mut self, id: TokenId) -> u32 {
        id as u32
    }

    fn write_close_span(&mut self, _id: TokenId) -> u32 {
        u32::MAX
    }
}

impl SpanReader for TokenIdSpans {
    fn read_span(&self, span: u32) -> TokenId {
        span as TokenId
    }
}

impl FlatTree {
    pub fn from_subtree(root: &Subtree, version: ProMacroExpanderVersion) -> FlatTree {
        FlatTree::from_subtree_with_spans(root, version, &mut TokenIdSpans)
    }

    pub fn from_subtree_with_spans(
        root: &Subtree,
        version: ProMacroExpanderVersion,
        spans: &mut dyn SpanWriter,
    ) -> FlatTree {
        let mut builder = FlatTreeBuilder::new(version, spans);
        builder.write(root);
        builder.into_flat_tree()
    }

    pub fn to_token_tree(
        &self,
        version: ProMacroExpanderVersion,
    ) -> Result<Subtree, InvalidFlatTree> {
        self.to_token_tree_with_spans(version, &TokenIdSpans)
    }

    pub fn to_token_tree_with_spans(
        &self,
        version: ProMacroExpanderVersion,
        spans: &dyn SpanReader,
    ) -> Result<Subtree, InvalidFlatTree> {
        let encode_close_span = version >= ProMacroExpanderVersion::EncodeCloseSpanVersion;
        let extended_leaf_data = version >= ProMacroExpanderVersion::ExtendedLeafData;
        let offset = usize::from(encode_close_span);
        let step_size = if encode_close_span { 5 } else { 4 };
        let literal_step_size = if extended_leaf_data { 4 } else { 2 };
        let ident_step_size = if extended_leaf_data { 3 } else { 2 };

        let get = |array: &[u32], index: usize| {
            array
                .get(index)
                .copied()
                .ok_or(InvalidFlatTree::OutOfBounds(index))
        };
        let text = |index: u32| {
            self.text
                .get(index as usize)
                .map(String::as_str)
                .ok_or(InvalidFlatTree::OutOfBounds(index as usize))
        };

        let subtree_count = self.subtree.len() / step_size;
        let mut res: Vec<Option<Subtree>> = vec![None; subtree_count];

        for subtree_index in (0..subtree_count).rev() {
            let i = subtree_index * step_size;
            let delimiter_id = spans.read_span(self.subtree[i]);
            let kind = self.subtree[i + offset + 1];
            let lo = self.subtree[i + offset + 2] as usize;
            let len = self.subtree[i + offset + 3] as usize;

            let mut token_trees = Vec::with_capacity(len.saturating_sub(lo));
            for j in lo..len {
                let idx_tag = get(&self.token_tree, j)?;
                let tag = idx_tag & 0b11;
                let idx = (idx_tag >> 2) as usize;
                let token_tree = match tag {
                    0b00 => {
                        // Subtrees are iterated in reverse, so children are already built
                        let child = (idx > subtree_index)
                            .then(|| res.get_mut(idx).and_then(Option::take))
                            .flatten()
                            .ok_or(InvalidFlatTree::InvalidSubtreeReference(idx))?;
                        TokenTree::Subtree(child)
                    }
                    0b01 => {
                        let index = idx * literal_step_size;
                        let id = spans.read_span(get(&self.literal, index)?);
                        let symbol = text(get(&self.literal, index + 1)?)?;
                        let text = if extended_leaf_data {
                            let kind = get(&self.literal, index + 2)?;
                            let suffix = match get(&self.literal, index + 3)? {
                                u32::MAX => "",
                                suffix => text(suffix)?,
                            };
                            literal_text(symbol, kind, suffix)
                        } else {
                            SmolStr::new(symbol)
                        };
                        Leaf::Literal(Literal { id, text }).into()
                    }
                    0b10 => {
                        let index = idx * 3;
                        let id = spans.read_span(get(&self.punct, index)?);
                        let code = get(&self.punct, index + 1)?;
                        let char =
                            char::from_u32(code).ok_or(InvalidFlatTree::InvalidChar(code))?;
                        let spacing = match get(&self.punct, index + 2)? {
                            0 => Spacing::Alone,
                            1 => Spacing::Joint,
                            spacing => return Err(InvalidFlatTree::UnknownSpacing(spacing)),
                        };
                        Leaf::Punct(Punct { char, spacing, id }).into()
                    }
                    _ => {
                        let index = idx * ident_step_size;
                        let id = spans.read_span(get(&self.ident, index)?);
                        let name = text(get(&self.ident, index + 1)?)?;
                        let is_raw = extended_leaf_data && get(&self.ident, index + 2)? == 1;
                        let text = if is_raw {
                            SmolStr::from(format!("r#{name}"))
                        } else {
                            SmolStr::new(name)
                        };
                        Leaf::Ident(Ident { id, text }).into()
                    }
                };
                token_trees.push(token_tree);
            }

            let delimiter_kind = match kind {
                0 => None,
                1 => Some(MacroBraces::Parens),
                2 => Some(MacroBraces::Braces),
                3 => Some(MacroBraces::Bracks),
                kind => return Err(InvalidFlatTree::UnknownDelimiterKind(kind)),
            };

            res[subtree_index] = Some(Subtree::new(
                delimiter_kind.map(|kind| Delimiter {
                    id: delimiter_id,
                    kind,
                }),
                token_trees,
            ));
        }

        res.into_iter()
            .next()
            .flatten()
            .ok_or(InvalidFlatTree::NoRoot)
    }
}

/// The kinds of literals in [`ProMacroExpanderVersion::ExtendedLeafData`] trees. Raw string
/// kinds carry the number of hashes in the second byte.
mod lit_kind {
    pub const ERR: u32 = 0;
    pub const BYTE: u32 = 1;
    pub const CHAR: u32 = 2;
    pub const INTEGER: u32 = 3;
    pub const FLOAT: u32 = 4;
    pub const STR: u32 = 5;
    pub const STR_RAW: u32 = 6;
    pub const BYTE_STR: u32 = 7;
    pub const BYTE_STR_RAW: u32 = 8;
    pub const C_STR: u32 = 9;
    pub const C_STR_RAW: u32 = 10;
}

/// Splits the text of a literal token into its symbol (the text between the quotes, or the
/// number without its suffix), its kind and its suffix.
fn split_literal(text: &str) -> (&str, u32, Option<&str>) {
    let err = (text, lit_kind::ERR, None);
    if text.starts_with(|c: char| c.is_ascii_digit()) {
        // The lexer splits float literals into several tokens
        let offsets = offsets_for_number(text);
        let symbol = offsets.value.map_or("", |it| it.substring(text));
        let is_float =
            symbol.contains('.') || !symbol.starts_with("0x") && symbol.contains(['e', 'E']);
        let kind = if is_float {
            lit_kind::FLOAT
        } else {
            lit_kind::INTEGER
        };
        return (symbol, kind, literal_suffix(text, offsets));
    }
    let [(element_type, len)] = lex(text)[..] else {
        return err;
    };
    if usize::from(len) != text.len() {
        return err;
    }
    let kind = match element_type {
        BYTE_LITERAL => lit_kind::BYTE,
        CHAR_LITERAL => lit_kind::CHAR,
        STRING_LITERAL => lit_kind::STR,
        RAW_STRING_LITERAL => lit_kind::STR_RAW,
        BYTE_STRING_LITERAL => lit_kind::BYTE_STR,
        RAW_BYTE_STRING_LITERAL => lit_kind::BYTE_STR_RAW,
        CSTRING_LITERAL => lit_kind::C_STR,
        RAW_CSTRING_LITERAL => lit_kind::C_STR_RAW,
        _ => return err,
    };
    let offsets = offsets_for_text(element_type, text);
    let symbol = offsets.value.map_or("", |it| it.substring(text));
    let kind = if matches!(
        kind,
        lit_kind::STR_RAW | lit_kind::BYTE_STR_RAW | lit_kind::C_STR_RAW
    ) {
        let hashes = offsets
            .open_delim
            .map_or(0, |it| it.substring(text).len().saturating_sub(1));
        kind | (hashes.min(u8::MAX as usize) as u32) << 8
    } else {
        kind
    };
    (symbol, kind, literal_suffix(text, offsets))
}

fn literal_suffix(text: &str, offsets: LiteralOffsets) -> Option<&str> {
    offsets
        .suffix
        .map(|it| it.substring(text))
        .filter(|it| *it != "_")
}

/// The inverse of [`split_literal`].
fn literal_text(symbol: &str, kind: u32, suffix: &str) -> SmolStr {
    let hashes = "#".repeat((kind >> 8 & 0xFF) as usize);
    let text = match kind & 0xFF {
        lit_kind::BYTE => format!("b'{symbol}'"),
        lit_kind::CHAR => format!("'{symbol}'"),
        lit_kind::STR => format!("\"{symbol}\""),
        lit_kind::STR_RAW => format!("r{hashes}\"{symbol}\"{hashes}"),
        lit_kind::BYTE_STR => format!("b\"{symbol}\""),
        lit_kind::BYTE_STR_RAW => format!("br{hashes}\"{symbol}\"{hashes}"),
        lit_kind::C_STR => format!("c\"{symbol}\""),
        lit_kind::C_STR_RAW => format!("cr{hashes}\"{symbol}\"{hashes}"),
        _ => symbol.to_owned(),
    };
    SmolStr::from(text + suffix)
}

struct FlatTreeBuilder<'a, 's> {
    spans: &'s mut dyn SpanWriter,
    encode_close_span: bool,
    extended_leaf_data: bool,
    work: VecDeque<(usize, &'a Subtree)>,
    string_table: FxHashMap<&'a str, u32>,

    subtree: Vec<u32>,
    literal: Vec<u32>,
    literal_count: usize,
    ident_count: usize,
    punct: Vec<u32>,
    ident: Vec<u32>,
    token_tree: Vec<u32>,
    text: Vec<String>,
}

impl<'a, 's> FlatTreeBuilder<'a, 's> {
    fn new(version: ProMacroExpanderVersion, spans: &'s mut dyn SpanWriter) -> Self {
        FlatTreeBuilder {
            spans,
            encode_close_span: version >= ProMacroExpanderVersion::EncodeCloseSpanVersion,
            extended_leaf_data: version >= ProMacroExpanderVersion::ExtendedLeafData,
            work: VecDeque::new(),
            string_table: FxHashMap::default(),
            subtree: Vec::new(),
            literal: Vec::new(),
            literal_count: 0,
            ident_count: 0,
            punct: Vec::new(),
            ident: Vec::new(),
            token_tree: Vec::new(),
            text: Vec::new(),
        }
    }

    fn into_flat_tree(self) -> FlatTree {
        FlatTree {
            subtree: self.subtree,
            literal: self.literal,
            punct: self.punct,
            ident: self.ident,
            token_tree: self.token_tree,
            text: self.text,
        }
    }

    fn step_size(&self) -> usize {
        if self.encode_close_span { 5 } else { 4 }
    }

    fn write(&mut self, root: &'a Subtree) {
        self.enqueue(root);
        while let Some((idx, subtree)) = self.work.pop_front() {
            self.write_subtree(idx, subtree);
        }
    }

    fn write_subtree(&mut self, subtree_id: usize, subtree: &'a Subtree) {
        let first_tt = self.token_tree.len();
        let n_tt = subtree.token_trees.len();
        self.token_tree.resize(first_tt + n_tt, u32::MAX);

        let offset = usize::from(self.encode_close_span);
        let base = subtree_id * self.step_size() + offset;
        self.subtree[base + 2] = first_tt as u32;
        self.subtree[base + 3] = (first_tt + n_tt) as u32;

        for (tt_index, child) in (first_tt..).zip(&subtree.token_trees) {
            let idx_tag = match child {
                TokenTree::Subtree(child) => {
                    let idx = self.enqueue(child);
                    idx << 2
                }
                TokenTree::Leaf(Leaf::Literal(child)) => {
                    let idx = self.literal_count as u32;
                    self.literal_count += 1;
                    self.literal.push(self.spans.write_span(child.id));
                    if self.extended_leaf_data {
                        let (symbol, kind, suffix) = split_literal(&child.text);
                        let symbol = self.intern(symbol);
                        let suffix = suffix.map_or(u32::MAX, |it| self.intern(it));
                        self.literal.extend([symbol, kind, suffix]);
                    } else {
                        let text = self.intern(&child.text);
                        self.literal.push(text);
                    }
                    (idx << 2) | 0b01
                }
                TokenTree::Leaf(Leaf::Punct(child)) => {
                    let idx = (self.punct.len() / 3) as u32;
                    self.punct.push(self.spans.write_span(child.id));
                    self.punct.push(u32::from(child.char));
                    self.punct.push(match child.spacing {
                        Spacing::Alone => 0,
                        Spacing::Joint => 1,
                    });
                    (idx << 2) | 0b10
                }
                TokenTree::Leaf(Leaf::Ident(child)) => {
                    let idx = self.ident_count as u32;
                    self.ident_count += 1;
                    self.ident.push(self.spans.write_span(child.id));
                    if self.extended_leaf_data {
                        let (name, is_raw) = match child.text.strip_prefix("r#") {
                            Some(name) => (name, true),
                            None => (child.text.as_str(), false),
                        };
                        let text = self.intern(name);
                        self.ident.extend([text, u32::from(is_raw)]);
                    } else {
                        let text = self.intern(&child.text);
                        self.ident.push(text);
                    }
                    (idx << 2) | 0b11
                }
            };
            self.token_tree[tt_index] = idx_tag;
        }
    }

    fn enqueue(&mut self, subtree: &'a Subtree) -> u32 {
        let idx = self.subtree.len() / self.step_size();
        let delimiter_id = subtree.delimiter.map_or(-1, |it| it.id);
        self.subtree.push(self.spans.write_span(delimiter_id));
        if self.encode_close_span {
            let close_span = self.spans.write_close_span(delimiter_id);
            self.subtree.push(close_span);
        }
        self.subtree
            .push(match subtree.delimiter.map(|it| it.kind) {
                None => 0,
                Some(MacroBraces::Parens) => 1,
                Some(MacroBraces::Braces) => 2,
                Some(MacroBraces::Bracks) => 3,
            });
        self.subtree.push(u32::MAX);
        self.subtree.push(u32::MAX);
        self.work.push_back((idx, subtree));
        idx as u32
    }

    fn intern(&mut self, text: &'a str) -> u32 {
        *self.string_table.entry(text).or_insert_with(|| {
            let idx = self.text.len() as u32;
            self.text.push(text.to_owned());
            idx
        })
    }
}
