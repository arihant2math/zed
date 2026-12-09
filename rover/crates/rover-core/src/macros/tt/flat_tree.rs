//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/tt/FlatTree.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/tt/FlatTreeJsonSerializer.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/tt/FlatTreeJsonDeserializer.kt

use std::collections::VecDeque;

use rover_syntax::literal::MacroBraces;
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};
use smol_str::SmolStr;

use super::token_tree::{Delimiter, Ident, Leaf, Literal, Punct, Spacing, Subtree, TokenTree};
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

impl FlatTree {
    pub fn from_subtree(root: &Subtree, version: ProMacroExpanderVersion) -> FlatTree {
        let mut builder =
            FlatTreeBuilder::new(version >= ProMacroExpanderVersion::EncodeCloseSpanVersion);
        builder.write(root);
        builder.into_flat_tree()
    }

    pub fn to_token_tree(
        &self,
        version: ProMacroExpanderVersion,
    ) -> Result<Subtree, InvalidFlatTree> {
        let encode_close_span = version >= ProMacroExpanderVersion::EncodeCloseSpanVersion;
        let offset = usize::from(encode_close_span);
        let step_size = if encode_close_span { 5 } else { 4 };

        let get = |array: &[u32], index: usize| {
            array
                .get(index)
                .copied()
                .ok_or(InvalidFlatTree::OutOfBounds(index))
        };
        let text = |index: u32| {
            self.text
                .get(index as usize)
                .map(SmolStr::new)
                .ok_or(InvalidFlatTree::OutOfBounds(index as usize))
        };

        let subtree_count = self.subtree.len() / step_size;
        let mut res: Vec<Option<Subtree>> = vec![None; subtree_count];

        for subtree_index in (0..subtree_count).rev() {
            let i = subtree_index * step_size;
            let delimiter_id = self.subtree[i] as i32;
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
                        let index = idx * 2;
                        Leaf::Literal(Literal {
                            id: get(&self.literal, index)? as i32,
                            text: text(get(&self.literal, index + 1)?)?,
                        })
                        .into()
                    }
                    0b10 => {
                        let index = idx * 3;
                        let id = get(&self.punct, index)? as i32;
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
                        let index = idx * 2;
                        Leaf::Ident(Ident {
                            id: get(&self.ident, index)? as i32,
                            text: text(get(&self.ident, index + 1)?)?,
                        })
                        .into()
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

struct FlatTreeBuilder<'a> {
    encode_close_span: bool,
    work: VecDeque<(usize, &'a Subtree)>,
    string_table: FxHashMap<&'a str, u32>,

    subtree: Vec<u32>,
    literal: Vec<u32>,
    punct: Vec<u32>,
    ident: Vec<u32>,
    token_tree: Vec<u32>,
    text: Vec<String>,
}

impl<'a> FlatTreeBuilder<'a> {
    fn new(encode_close_span: bool) -> FlatTreeBuilder<'a> {
        FlatTreeBuilder {
            encode_close_span,
            work: VecDeque::new(),
            string_table: FxHashMap::default(),
            subtree: Vec::new(),
            literal: Vec::new(),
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
                    let idx = (self.literal.len() / 2) as u32;
                    let text = self.intern(&child.text);
                    self.literal.push(child.id as u32);
                    self.literal.push(text);
                    (idx << 2) | 0b01
                }
                TokenTree::Leaf(Leaf::Punct(child)) => {
                    let idx = (self.punct.len() / 3) as u32;
                    self.punct.push(child.id as u32);
                    self.punct.push(u32::from(child.char));
                    self.punct.push(match child.spacing {
                        Spacing::Alone => 0,
                        Spacing::Joint => 1,
                    });
                    (idx << 2) | 0b10
                }
                TokenTree::Leaf(Leaf::Ident(child)) => {
                    let idx = (self.ident.len() / 2) as u32;
                    let text = self.intern(&child.text);
                    self.ident.push(child.id as u32);
                    self.ident.push(text);
                    (idx << 2) | 0b11
                }
            };
            self.token_tree[tt_index] = idx_tag;
        }
    }

    fn enqueue(&mut self, subtree: &'a Subtree) -> u32 {
        let idx = self.subtree.len() / self.step_size();
        let delimiter_id = subtree.delimiter.map_or(-1, |it| it.id);
        self.subtree.push(delimiter_id as u32);
        if self.encode_close_span {
            // The close span id
            self.subtree.push(u32::MAX);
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
