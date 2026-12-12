use indexmap::IndexSet;
use rustc_hash::FxHashMap;

use crate::macros::tt::{Leaf, SpanReader, SpanWriter, TokenId, TokenMap, TokenMetadata};

/// A rust-analyzer span: a text range relative to an anchor (a file and an AST node in it)
/// together with a syntax context. Serialized as five `u32`s.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SpanData {
    pub file_id: u32,
    pub ast_id: u32,
    pub start: u32,
    pub end: u32,
    pub ctx: u32,
}

impl SpanData {
    const LEN: usize = 5;

    /// A span of the macro input. All spans share the anchor and the root syntax context, so
    /// that the server can join and re-locate them; the ids are neither the fixup anchor nor a
    /// macro-generated context in any protocol version.
    fn in_input(start: u32, end: u32) -> SpanData {
        SpanData {
            file_id: 0,
            ast_id: 0,
            start,
            end,
            ctx: 0,
        }
    }

    fn range(&self) -> (u32, u32) {
        (self.start, self.end)
    }

    pub fn serialize_all(spans: impl IntoIterator<Item = SpanData>) -> Vec<u32> {
        spans
            .into_iter()
            .flat_map(|it| [it.file_id, it.ast_id, it.start, it.end, it.ctx])
            .collect()
    }

    /// The spans of a serialized span data table. A trailing incomplete span is ignored.
    pub fn deserialize_all(table: &[u32]) -> Vec<SpanData> {
        table
            .as_chunks::<{ SpanData::LEN }>()
            .0
            .iter()
            .map(|it| SpanData {
                file_id: it[0],
                ast_id: it[1],
                start: it[2],
                end: it[3],
                ctx: it[4],
            })
            .collect()
    }
}

/// The span data table of an `ExpandMacro` request in the
/// [`SpanMode::RustAnalyzer`](super::SpanMode::RustAnalyzer) span mode.
///
/// The spans of the trees sent to the server are indices into this table. Every token gets a
/// span with its source range, so proc macros that join, re-locate or re-resolve spans keep
/// pointing into the macro input; the spans of the expansion are mapped back to token ids by
/// their ranges. Tokens without a known source position (unmapped tokens, tokens of macro
/// definitions and the call site) get distinct empty spans past the end of the input.
/// The source range of a token and, for a subtree, of its close delimiter.
type TokenSourceRanges = ((u32, u32), Option<(u32, u32)>);

#[derive(Debug, Clone, Default)]
pub struct SpanDataTable {
    spans: IndexSet<SpanData>,
    /// The source ranges of tokens (the open delimiter for subtrees) and close delimiters.
    source_ranges: FxHashMap<TokenId, TokenSourceRanges>,
    /// Token ids by their span range. Close delimiters are not included: as in the token id
    /// span mode, a token spanned with a close delimiter is not mapped.
    tokens: FxHashMap<(u32, u32), TokenId>,
    token_spans: FxHashMap<TokenId, u32>,
    close_spans: FxHashMap<TokenId, u32>,
    next_synthetic_offset: u32,
    call_site: u32,
}

impl SpanDataTable {
    /// A table for trees whose token ids index `token_map`, or for trees without source
    /// positions if `token_map` is `None`.
    pub fn new(token_map: Option<&TokenMap>) -> SpanDataTable {
        let source_ranges: FxHashMap<TokenId, TokenSourceRanges> = token_map
            .into_iter()
            .flat_map(|it| it.map.iter().enumerate())
            .map(|(id, metadata)| (id as TokenId, source_ranges(metadata)))
            .collect();
        let input_end = source_ranges
            .values()
            .flat_map(|(open, close)| [Some(open.1), close.map(|it| it.1)])
            .flatten()
            .max();
        let mut table = SpanDataTable {
            source_ranges,
            next_synthetic_offset: input_end.map_or(0, |it| it + 1),
            ..SpanDataTable::default()
        };
        table.call_site = table.synthetic_span();
        table
    }

    /// The span of the macro call, used for the def, call and mixed site. Tokens spanned with
    /// it are not mapped.
    pub fn call_site(&self) -> u32 {
        self.call_site
    }

    pub fn serialize(&self) -> Vec<u32> {
        SpanData::serialize_all(self.spans.iter().copied())
    }

    /// The reader of the spans of an `ExpandMacroExtended` response: indices into
    /// `response_table`, which extends this table with the spans the proc macro created.
    pub fn with_response_spans(&self, response_table: &[u32]) -> ResponseSpans<'_> {
        ResponseSpans {
            request: self,
            spans: SpanData::deserialize_all(response_table),
        }
    }

    fn token_id(&self, span: Option<&SpanData>) -> TokenId {
        span.and_then(|it| self.tokens.get(&it.range()))
            .copied()
            .unwrap_or(-1)
    }

    fn insert(&mut self, span: SpanData) -> u32 {
        self.spans.insert_full(span).0 as u32
    }

    fn synthetic_span(&mut self) -> u32 {
        let offset = self.next_synthetic_offset;
        self.next_synthetic_offset += 1;
        self.insert(SpanData::in_input(offset, offset))
    }
}

impl SpanWriter for SpanDataTable {
    fn write_span(&mut self, id: TokenId) -> u32 {
        if let Some(&index) = self.token_spans.get(&id) {
            return index;
        }
        let index = match self.source_ranges.get(&id) {
            Some(&((start, end), _)) => self.insert(SpanData::in_input(start, end)),
            None => self.synthetic_span(),
        };
        let range = self.spans[index as usize].range();
        self.tokens.entry(range).or_insert(id);
        self.token_spans.insert(id, index);
        index
    }

    fn write_close_span(&mut self, id: TokenId) -> u32 {
        if let Some(&index) = self.close_spans.get(&id) {
            return index;
        }
        let index = match self.source_ranges.get(&id) {
            Some(&(_, Some((start, end)))) => self.insert(SpanData::in_input(start, end)),
            _ => self.write_span(id),
        };
        self.close_spans.insert(id, index);
        index
    }
}

impl SpanReader for SpanDataTable {
    fn read_span(&self, span: u32) -> TokenId {
        self.token_id(self.spans.get_index(span as usize))
    }
}

/// See [`SpanDataTable::with_response_spans`].
#[derive(Debug)]
pub struct ResponseSpans<'a> {
    request: &'a SpanDataTable,
    spans: Vec<SpanData>,
}

impl SpanReader for ResponseSpans<'_> {
    fn read_span(&self, span: u32) -> TokenId {
        self.request.token_id(self.spans.get(span as usize))
    }
}

fn source_ranges(metadata: &TokenMetadata) -> TokenSourceRanges {
    let single_char = |start: u32| (start, start + 1);
    match metadata {
        TokenMetadata::Token {
            start_offset,
            origin,
            ..
        } => {
            let len = match origin {
                Leaf::Literal(it) => it.text.len(),
                Leaf::Ident(it) => it.text.len(),
                Leaf::Punct(it) => it.char.len_utf8(),
            };
            ((*start_offset, start_offset + len as u32), None)
        }
        TokenMetadata::Delimiter { open, close, .. } => (
            single_char(open.start_offset),
            close.as_ref().map(|it| single_char(it.start_offset)),
        ),
    }
}
