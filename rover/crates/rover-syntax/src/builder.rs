use std::collections::VecDeque;

use rover_base::text::{TextRange, TextSize};
use rover_base::user_data::UserDataMap;

use crate::green::{GreenNode, GreenNodeBuilder, LazyParser, RawSyntaxKind};
use crate::token_set::TokenSet;

pub(crate) const MAX_RECURSION_LEVEL: i32 = 1000;
const MAX_VARIANTS_SIZE: usize = 10000;
const MAX_VARIANTS_TO_DISPLAY: usize = 50;
const MAX_ERROR_TOKEN_TEXT: usize = 20;
const MAX_CHILDREN_IN_TREE: usize = 10;

/// Decides how many of the whitespace and comment tokens around a marker edge end up before
/// the edge. `tokens` are the trivia tokens at the edge; the result is an index into them.
pub trait WhitespacesAndCommentsBinder: Sync {
    fn edge_position(
        &self,
        tokens: &[RawSyntaxKind],
        at_stream_edge: bool,
        getter: &TokenTextGetter<'_>,
    ) -> usize;

    /// Recursive binders may move the edges of all markers sharing the edge position.
    fn is_recursive(&self) -> bool {
        false
    }
}

impl<F> WhitespacesAndCommentsBinder for F
where
    F: Fn(&[RawSyntaxKind], bool, &TokenTextGetter<'_>) -> usize + Sync,
{
    fn edge_position(
        &self,
        tokens: &[RawSyntaxKind],
        at_stream_edge: bool,
        getter: &TokenTextGetter<'_>,
    ) -> usize {
        self(tokens, at_stream_edge, getter)
    }
}

impl std::fmt::Debug for dyn WhitespacesAndCommentsBinder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("WhitespacesAndCommentsBinder")
    }
}

pub type Binder = &'static dyn WhitespacesAndCommentsBinder;

/// Gives binders access to the text of the trivia tokens they are deciding about.
pub struct TokenTextGetter<'a> {
    text: &'a str,
    starts: &'a [u32],
}

impl<'a> TokenTextGetter<'a> {
    pub fn get(&self, index: usize) -> &'a str {
        match (self.starts.get(index), self.starts.get(index + 1)) {
            (Some(&start), Some(&end)) => self
                .text
                .get(start as usize..end as usize)
                .unwrap_or_default(),
            _ => "",
        }
    }
}

fn bind_all_to_the_left(tokens: &[RawSyntaxKind], _: bool, _: &TokenTextGetter<'_>) -> usize {
    tokens.len()
}

fn bind_all_to_the_right(_: &[RawSyntaxKind], _: bool, _: &TokenTextGetter<'_>) -> usize {
    0
}

/// Leaves preceding trivia outside of the node.
pub(crate) static DEFAULT_LEFT_BINDER: Binder = &bind_all_to_the_left;
/// Leaves following trivia outside of the node.
pub(crate) static DEFAULT_RIGHT_BINDER: Binder = &bind_all_to_the_right;
/// Pulls preceding trivia into the node.
pub(crate) static GREEDY_LEFT_BINDER: Binder = &bind_all_to_the_right;
/// Pulls following trivia into the node.
pub static GREEDY_RIGHT_BINDER: Binder = &bind_all_to_the_left;

/// A left binder that pulls the trivia starting at the first comment of `0` into the node.
pub struct LeadingCommentsBinder(pub TokenSet);

impl WhitespacesAndCommentsBinder for LeadingCommentsBinder {
    fn edge_position(&self, tokens: &[RawSyntaxKind], _: bool, _: &TokenTextGetter<'_>) -> usize {
        tokens
            .iter()
            .position(|&kind| self.0.contains(kind))
            .unwrap_or(tokens.len())
    }
}

/// A right binder that pulls the trivia up to the last comment of `0` into the node.
pub struct TrailingCommentsBinder(pub TokenSet);

impl WhitespacesAndCommentsBinder for TrailingCommentsBinder {
    fn edge_position(&self, tokens: &[RawSyntaxKind], _: bool, _: &TokenTextGetter<'_>) -> usize {
        tokens
            .iter()
            .rposition(|&kind| self.0.contains(kind))
            .map_or(0, |index| index + 1)
    }
}

/// The language specific part of a [`PsiBuilder`], IntelliJ's `ParserDefinition` plus the
/// generated parser's element type sets.
pub struct PsiBuilderConfig {
    pub whitespaces: TokenSet,
    pub comments: TokenSet,
    pub error_kind: RawSyntaxKind,
    /// The kind of the chunks `parse_as_tree` groups unparsed tokens into.
    pub dummy_block_kind: RawSyntaxKind,
    /// The structural brace pair used for error recovery.
    pub braces: Option<(RawSyntaxKind, RawSyntaxKind)>,
    /// Kinds whose empty nodes stick to the following token instead of the preceding one.
    pub left_bound_kinds: TokenSet,
    /// Collapsed markers of these kinds become lazily parsed nodes.
    pub lazy_kinds: TokenSet,
    pub lazy_parser: Option<LazyParser>,
    /// Sets of kinds that extend each other (Grammar-Kit's `EXTENDS_SETS_`).
    pub extends_sets: &'static [TokenSet],
    pub case_sensitive: bool,
    /// The debug name of a kind, used in "expected" error messages.
    pub token_name: fn(RawSyntaxKind) -> &'static str,
}

impl PsiBuilderConfig {
    pub fn is_whitespace_or_comment(&self, kind: RawSyntaxKind) -> bool {
        self.whitespaces.contains(kind) || self.comments.contains(kind)
    }
}

/// A position in the production list of a [`PsiBuilder`], IntelliJ's `PsiBuilder.Marker`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Marker(u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MarkerKind {
    Start,
    Error,
}

#[derive(Debug, Clone)]
struct MarkerData {
    kind: MarkerKind,
    lexeme_index: i32,
    done_lexeme: i32,
    element_type: Option<RawSyntaxKind>,
    collapsed: bool,
    /// The rarely set parts of a marker, kept out of line to keep markers small.
    extra: Option<Box<MarkerExtra>>,
}

#[derive(Debug, Clone, Default)]
struct MarkerExtra {
    error_message: Option<String>,
    left_binder: Option<Binder>,
    right_binder: Option<Binder>,
}

impl MarkerData {
    fn new(kind: MarkerKind, lexeme_index: i32) -> MarkerData {
        MarkerData {
            kind,
            lexeme_index,
            done_lexeme: -1,
            element_type: None,
            collapsed: false,
            extra: None,
        }
    }

    fn extra_mut(&mut self) -> &mut MarkerExtra {
        self.extra.get_or_insert_with(Box::default)
    }

    fn error_message(&self) -> Option<&str> {
        self.extra.as_deref()?.error_message.as_deref()
    }

    fn lexeme_index(&self, done: bool) -> i32 {
        if done {
            self.done_lexeme
        } else {
            self.lexeme_index
        }
    }

    fn set_lexeme_index(&mut self, lexeme_index: i32, done: bool) {
        if done {
            self.done_lexeme = lexeme_index;
        } else {
            self.lexeme_index = lexeme_index;
        }
    }

    fn binder(&self, done: bool) -> Binder {
        match self.kind {
            MarkerKind::Error => DEFAULT_RIGHT_BINDER,
            MarkerKind::Start if done => self
                .extra
                .as_deref()
                .and_then(|extra| extra.right_binder)
                .unwrap_or(DEFAULT_RIGHT_BINDER),
            MarkerKind::Start => self
                .extra
                .as_deref()
                .and_then(|extra| extra.left_binder)
                .unwrap_or(DEFAULT_LEFT_BINDER),
        }
    }

    fn is_done(&self) -> bool {
        self.done_lexeme != -1
    }
}

impl Marker {
    fn data(self, builder: &PsiBuilder) -> &MarkerData {
        &builder.markers[self.0 as usize]
    }

    fn data_mut(self, builder: &mut PsiBuilder) -> &mut MarkerData {
        &mut builder.markers[self.0 as usize]
    }

    pub fn precede(self, builder: &mut PsiBuilder) -> Marker {
        let lexeme_index = self.data(builder).lexeme_index;
        debug_assert!(lexeme_index >= 0, "preceding a disposed marker");
        let marker = builder.allocate(MarkerKind::Start, lexeme_index);
        builder.add_before(marker, self);
        marker
    }

    /// Removes the marker, keeping everything parsed after it.
    pub fn drop(self, builder: &mut PsiBuilder) {
        if self.data(builder).is_done() {
            let done_id = -(self.0 as i32);
            if let Some(index) = builder.production.iter().rposition(|&id| id == done_id) {
                builder.production.remove(index);
            }
        }
        if let Some(index) = builder.index_of(self) {
            builder.production.remove(index);
        }
        builder.free(self);
    }

    /// Restores the lexer and the production list to the state when the marker was created.
    pub fn rollback_to(self, builder: &mut PsiBuilder) {
        builder.rollback_to(self);
    }

    pub fn done(self, builder: &mut PsiBuilder, kind: RawSyntaxKind) {
        self.data_mut(builder).element_type = Some(kind);
        builder.process_done(self, None, None);
    }

    /// Completes the marker as a single leaf (or lazy node) holding all its tokens.
    pub fn collapse(self, builder: &mut PsiBuilder, kind: RawSyntaxKind) {
        self.done(builder, kind);
        self.data_mut(builder).collapsed = true;
    }

    pub fn done_before(self, builder: &mut PsiBuilder, kind: RawSyntaxKind, before: Marker) {
        self.data_mut(builder).element_type = Some(kind);
        builder.process_done(self, None, Some(before));
    }

    /// Like [`Marker::done_before`], additionally reporting an error just before `before`.
    pub fn done_before_with_error(
        self,
        builder: &mut PsiBuilder,
        kind: RawSyntaxKind,
        before: Marker,
        message: impl Into<String>,
    ) {
        let lexeme_index = before.data(builder).lexeme_index;
        let error = builder.allocate(MarkerKind::Error, lexeme_index);
        error.data_mut(builder).extra_mut().error_message = Some(message.into());
        builder.add_before(error, before);
        self.done_before(builder, kind, before);
    }

    pub fn error(self, builder: &mut PsiBuilder, message: impl Into<String>) {
        let error_kind = builder.config.error_kind;
        self.data_mut(builder).element_type = Some(error_kind);
        builder.process_done(self, Some(message.into()), None);
    }

    pub fn error_before(
        self,
        builder: &mut PsiBuilder,
        message: impl Into<String>,
        before: Marker,
    ) {
        let error_kind = builder.config.error_kind;
        self.data_mut(builder).element_type = Some(error_kind);
        builder.process_done(self, Some(message.into()), Some(before));
    }

    /// Changes the kind of an already done marker.
    pub fn remap_token_type(self, builder: &mut PsiBuilder, kind: RawSyntaxKind) {
        debug_assert!(self.data(builder).is_done(), "marker is not done yet");
        self.data_mut(builder).element_type = Some(kind);
    }

    pub fn set_custom_edge_token_binders(
        self,
        builder: &mut PsiBuilder,
        left: Option<Binder>,
        right: Option<Binder>,
    ) {
        if left.is_none() && right.is_none() {
            return;
        }
        let extra = self.data_mut(builder).extra_mut();
        if left.is_some() {
            extra.left_binder = left;
        }
        if right.is_some() {
            extra.right_binder = right;
        }
    }

    /// The kind the marker was completed with; `None` while it is not done.
    pub fn token_type(self, builder: &PsiBuilder) -> Option<RawSyntaxKind> {
        let data = self.data(builder);
        match data.kind {
            MarkerKind::Start => data.element_type,
            MarkerKind::Error => Some(builder.config.error_kind),
        }
    }

    pub fn is_done(self, builder: &PsiBuilder) -> bool {
        self.data(builder).is_done()
    }

    pub fn is_collapsed(self, builder: &PsiBuilder) -> bool {
        self.data(builder).collapsed
    }

    pub fn error_message(self, builder: &PsiBuilder) -> Option<&str> {
        self.data(builder).error_message()
    }

    /// The index of the first lexeme of the marker.
    pub fn start_index(self, builder: &PsiBuilder) -> i32 {
        self.data(builder).lexeme_index
    }

    /// The index of the lexeme following the marker, or -1 if it is not done.
    pub fn end_index(self, builder: &PsiBuilder) -> i32 {
        let data = self.data(builder);
        match data.kind {
            MarkerKind::Start => data.done_lexeme,
            MarkerKind::Error => data.lexeme_index,
        }
    }

    pub fn start_offset(self, builder: &PsiBuilder) -> TextSize {
        builder.lexeme_start(self.start_index(builder))
    }

    pub fn end_offset(self, builder: &PsiBuilder) -> TextSize {
        builder.lexeme_start(self.end_index(builder))
    }

    /// The text of a done marker.
    pub fn text(self, builder: &PsiBuilder) -> Option<&str> {
        if !self.is_done(builder) {
            return None;
        }
        let range = TextRange::try_new(self.start_offset(builder), self.end_offset(builder))?;
        builder.text.get(std::ops::Range::<usize>::from(range))
    }
}

bitflags::bitflags! {
    /// Grammar-Kit section modifiers.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
    pub struct Modifiers: u8 {
        const COLLAPSE = 0x1;
        const LEFT = 0x2;
        const LEFT_INNER = 0x4;
        const AND = 0x8;
        const NOT = 0x10;
        const UPPER = 0x20;
    }
}

/// A parsing function as passed around by generated parsers.
pub type Parser<'a> = &'a dyn Fn(&mut PsiBuilder, i32) -> bool;

pub(crate) fn token_advancer(builder: &mut PsiBuilder, _level: i32) -> bool {
    if builder.eof() {
        return false;
    }
    builder.advance_lexer();
    true
}

pub fn true_condition(_builder: &mut PsiBuilder, _level: i32) -> bool {
    true
}

#[derive(Debug, Clone, Copy)]
pub enum Hook {
    LeftBinder(Binder),
    RightBinder(Binder),
    WsBinders(Binder, Binder),
}

impl Hook {
    fn run(self, builder: &mut PsiBuilder, marker: Option<Marker>) -> Option<Marker> {
        let marker = marker?;
        let (left, right) = match self {
            Hook::LeftBinder(binder) => (Some(binder), None),
            Hook::RightBinder(binder) => (None, Some(binder)),
            Hook::WsBinders(left, right) => (Some(left), Some(right)),
        };
        marker.set_custom_edge_token_binders(builder, left, right);
        Some(marker)
    }
}

/// A section of the parser being executed, Grammar-Kit's `GeneratedParserUtilBase.Frame`.
#[derive(Debug, Clone, Default)]
pub struct Frame {
    pub element_type: Option<RawSyntaxKind>,
    pub offset: TextSize,
    pub position: i32,
    pub level: i32,
    pub modifiers: Modifiers,
    pub name: Option<&'static str>,
    pub variant_count: usize,
    pub error_reported_at: i32,
    pub last_variant_at: i32,
    pub left_marker: Option<Marker>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VariantObject {
    Token(RawSyntaxKind),
    Text(&'static str),
}

#[derive(Debug, Clone, Copy)]
struct Variant {
    position: i32,
    object: VariantObject,
}

/// Error reporting state of generated parsers, Grammar-Kit's `ErrorState`.
#[derive(Debug)]
pub struct ErrorState {
    frames: Vec<Frame>,
    variants: Vec<Variant>,
    unexpected: Vec<Variant>,
    pub predicate_count: i32,
    pub level: i32,
    pub predicate_sign: bool,
    pub suppress_errors: bool,
    hooks: Vec<(Hook, i32)>,
    pub alt_mode: bool,
    pub token_advancer: fn(&mut PsiBuilder, i32) -> bool,
}

impl Default for ErrorState {
    fn default() -> ErrorState {
        ErrorState {
            frames: Vec::new(),
            variants: Vec::new(),
            unexpected: Vec::new(),
            predicate_count: 0,
            level: 0,
            predicate_sign: true,
            suppress_errors: false,
            hooks: Vec::new(),
            alt_mode: false,
            token_advancer,
        }
    }
}

impl ErrorState {
    pub fn current_frame(&self) -> Option<&Frame> {
        self.frames.last()
    }

    pub fn current_frame_mut(&mut self) -> Option<&mut Frame> {
        self.frames.last_mut()
    }

    /// The current frame followed by its parents.
    pub fn frames(&self) -> impl Iterator<Item = &Frame> {
        self.frames.iter().rev()
    }

    /// Makes `frame` the current frame, as if a section had been entered.
    pub fn push_frame(&mut self, frame: Frame) {
        self.frames.push(frame);
    }

    pub fn clear_variants_of(&mut self, frame: Option<&mut Frame>) {
        let start = frame.as_ref().map_or(0, |frame| frame.variant_count);
        self.clear_variants(true, start);
        if let Some(frame) = frame {
            frame.last_variant_at = -1;
        }
    }

    fn clear_variants(&mut self, expected: bool, start: usize) {
        let list = if expected {
            &mut self.variants
        } else {
            &mut self.unexpected
        };
        list.truncate(start);
    }

    fn push_variant(list: &mut Vec<Variant>, variant: Variant) {
        if list.len() >= MAX_VARIANTS_SIZE {
            let len = list.len();
            list.drain(MAX_VARIANTS_SIZE / 4..len - MAX_VARIANTS_SIZE / 4);
        }
        list.push(variant);
    }

    fn type_extends(
        &self,
        config: &PsiBuilderConfig,
        child: RawSyntaxKind,
        parent: RawSyntaxKind,
    ) -> bool {
        child == parent
            || config
                .extends_sets
                .iter()
                .any(|set| set.contains(child) && set.contains(parent))
    }

    fn expected(&self, config: &PsiBuilderConfig, position: i32, expected: bool) -> String {
        let list = if expected {
            &self.variants
        } else {
            &self.unexpected
        };
        let mut strings: Vec<&str> = Vec::new();
        for variant in list.iter().filter(|variant| variant.position == position) {
            let text = match variant.object {
                VariantObject::Token(kind) => (config.token_name)(kind),
                VariantObject::Text(text) => text,
            };
            if !strings.contains(&text) {
                strings.push(text);
            }
        }
        strings.sort_unstable();
        let mut result = String::new();
        let mut count = 0;
        for text in strings.into_iter().filter(|text| !text.is_empty()) {
            count += 1;
            if count > 1 {
                if count > MAX_VARIANTS_TO_DISPLAY {
                    result.push_str(" and ...");
                    break;
                }
                result.push_str(", ");
            }
            let first = text.chars().next().unwrap_or_default();
            if first == '<' || first == '_' || first == '$' || first.is_alphabetic() {
                result.push_str(text);
            } else {
                result.push('\'');
                result.push_str(text);
                result.push('\'');
            }
        }
        if count > 1
            && count < MAX_VARIANTS_TO_DISPLAY
            && let Some(index) = result.rfind(", ")
        {
            result.replace_range(index..index + 1, " or");
        }
        result
    }
}

/// Builds a lossless green tree from a token stream under the control of a recursive descent
/// parser, the counterpart of IntelliJ's `PsiBuilderImpl` together with Grammar-Kit's
/// `GeneratedParserUtilBase` runtime.
pub struct PsiBuilder {
    config: &'static PsiBuilderConfig,
    text: String,
    lex_starts: Vec<u32>,
    lex_types: Vec<RawSyntaxKind>,
    /// The original kinds of remapped lexemes, ordered by lexeme index.
    types_to_restore_on_rollback: Vec<(usize, RawSyntaxKind)>,
    current_lexeme: usize,
    token_type_checked: bool,
    markers: Vec<MarkerData>,
    free_markers: Vec<u32>,
    production: Vec<i32>,
    flags: u32,
    flag_stack: Vec<u32>,
    user_data: UserDataMap,
    pub state: ErrorState,
}

impl PsiBuilder {
    /// Creates a builder over `text` split into `lexemes` (kind and length of each token).
    pub fn new(
        config: &'static PsiBuilderConfig,
        text: impl Into<String>,
        lexemes: impl IntoIterator<Item = (RawSyntaxKind, TextSize)>,
    ) -> PsiBuilder {
        let text = text.into();
        let text_len = TextSize::of(&text);
        let mut lex_starts = Vec::new();
        let mut lex_types = Vec::new();
        let mut offset = TextSize::ZERO;
        for (kind, len) in lexemes {
            if offset + len > text_len {
                tracing::error!("lexemes exceed the length of the text");
                break;
            }
            lex_starts.push(offset.raw());
            lex_types.push(kind);
            offset += len;
        }
        if offset < text_len {
            tracing::error!("lexemes do not cover the whole text");
            lex_starts.push(offset.raw());
            lex_types.push(config.error_kind);
        }
        lex_starts.push(text_len.raw());
        PsiBuilder {
            config,
            text,
            lex_starts,
            lex_types,
            types_to_restore_on_rollback: Vec::new(),
            current_lexeme: 0,
            token_type_checked: false,
            // Index 0 is never used so that done markers can be stored as negated ids.
            markers: vec![MarkerData::new(MarkerKind::Start, -1)],
            free_markers: Vec::new(),
            production: Vec::new(),
            flags: 0,
            flag_stack: Vec::new(),
            user_data: UserDataMap::new(),
            state: ErrorState::default(),
        }
    }

    pub fn config(&self) -> &'static PsiBuilderConfig {
        self.config
    }

    pub fn user_data(&self) -> &UserDataMap {
        &self.user_data
    }

    pub fn flags(&self) -> u32 {
        self.flags
    }

    pub fn set_flags(&mut self, flags: u32) {
        self.flags = flags;
    }

    /// Saves the current flags on the flag stack and replaces them with `flags`.
    pub fn push_flags(&mut self, flags: u32) {
        self.flag_stack.push(self.flags);
        self.flags = flags;
    }

    /// Restores the flags saved by the matching [`PsiBuilder::push_flags`].
    pub fn pop_flags(&mut self) {
        match self.flag_stack.pop() {
            Some(flags) => self.flags = flags,
            None => tracing::error!("pop_flags called on an empty flag stack"),
        }
    }

    pub fn original_text(&self) -> &str {
        &self.text
    }

    pub fn lexeme_count(&self) -> usize {
        self.lex_types.len()
    }

    fn lexeme_start(&self, index: i32) -> TextSize {
        let index = usize::try_from(index)
            .unwrap_or(0)
            .min(self.lex_types.len());
        TextSize::new(self.lex_starts[index])
    }

    pub fn is_whitespace_or_comment(&self, kind: RawSyntaxKind) -> bool {
        self.config.is_whitespace_or_comment(kind)
    }

    fn skip_whitespace(&mut self) {
        while self.current_lexeme < self.lex_types.len()
            && self.is_whitespace_or_comment(self.lex_types[self.current_lexeme])
        {
            self.current_lexeme += 1;
        }
    }

    pub fn eof(&mut self) -> bool {
        if !self.token_type_checked {
            self.token_type_checked = true;
            self.skip_whitespace();
        }
        self.current_lexeme >= self.lex_types.len()
    }

    /// The kind of the current non-trivia token, `None` at the end of input.
    pub fn token_type(&mut self) -> Option<RawSyntaxKind> {
        if self.eof() {
            return None;
        }
        Some(self.lex_types[self.current_lexeme])
    }

    pub fn token_text(&mut self) -> Option<&str> {
        if self.eof() {
            return None;
        }
        let start = self.lex_starts[self.current_lexeme] as usize;
        let end = self.lex_starts[self.current_lexeme + 1] as usize;
        self.text.get(start..end)
    }

    pub fn advance_lexer(&mut self) {
        if self.eof() {
            return;
        }
        self.token_type_checked = false;
        self.current_lexeme += 1;
    }

    /// Advances over `steps` raw lexemes, trivia included.
    pub fn raw_advance_lexer(&mut self, steps: usize) {
        if steps == 0 {
            return;
        }
        self.current_lexeme = self
            .current_lexeme
            .saturating_add(steps)
            .min(self.lex_types.len());
        self.token_type_checked = false;
    }

    pub fn advance_to_eof(&mut self) {
        self.raw_advance_lexer(self.lex_types.len() - self.current_lexeme);
    }

    /// The kind of the `steps`-th non-trivia token after the current one.
    pub fn look_ahead(&self, steps: usize) -> Option<RawSyntaxKind> {
        let mut current = self.shift_over_whitespace_forward(self.current_lexeme);
        for _ in 0..steps {
            current = self.shift_over_whitespace_forward(current + 1);
        }
        self.lex_types.get(current).copied()
    }

    fn shift_over_whitespace_forward(&self, mut index: usize) -> usize {
        while index < self.lex_types.len() && self.is_whitespace_or_comment(self.lex_types[index]) {
            index += 1;
        }
        index
    }

    /// The kind of the raw lexeme `steps` away from the current position, trivia included.
    pub fn raw_lookup(&self, steps: i32) -> Option<RawSyntaxKind> {
        let index = self.current_lexeme as i64 + i64::from(steps);
        usize::try_from(index)
            .ok()
            .and_then(|index| self.lex_types.get(index).copied())
    }

    /// The start offset of the raw lexeme `steps` away from the current position, -1 before
    /// the start and the text length past the end.
    pub fn raw_token_type_start(&self, steps: i32) -> i64 {
        let index = self.current_lexeme as i64 + i64::from(steps);
        if index < 0 {
            return -1;
        }
        match usize::try_from(index) {
            Ok(index) if index < self.lex_types.len() => i64::from(self.lex_starts[index]),
            _ => self.text.len() as i64,
        }
    }

    pub fn raw_token_index(&self) -> usize {
        self.current_lexeme
    }

    fn position(&self) -> i32 {
        self.current_lexeme as i32
    }

    pub fn current_offset(&mut self) -> TextSize {
        if self.eof() {
            return TextSize::of(&self.text);
        }
        TextSize::new(self.lex_starts[self.current_lexeme])
    }

    pub fn remap_current_token(&mut self, kind: RawSyntaxKind) {
        if let Some(slot) = self.lex_types.get_mut(self.current_lexeme) {
            *slot = kind;
        }
    }

    pub fn remap_current_token_and_restore_on_rollback(&mut self, kind: RawSyntaxKind) {
        if let Some(&old) = self.lex_types.get(self.current_lexeme) {
            if self
                .types_to_restore_on_rollback
                .last()
                .is_none_or(|&(index, _)| index < self.current_lexeme)
            {
                self.types_to_restore_on_rollback
                    .push((self.current_lexeme, old));
            }
            self.remap_current_token(kind);
        }
    }

    pub fn mark(&mut self) -> Marker {
        if !self.production.is_empty() {
            self.skip_whitespace();
        }
        let marker = self.allocate(MarkerKind::Start, self.position());
        self.production.push(marker.0 as i32);
        marker
    }

    /// Reports an error at the current position, unless one was just reported there.
    pub fn error(&mut self, message: impl Into<String>) {
        if let Some(&last) = self.production.last()
            && last > 0
        {
            let data = &self.markers[last as usize];
            if data.kind == MarkerKind::Error && data.lexeme_index == self.position() {
                return;
            }
        }
        let error = self.allocate(MarkerKind::Error, self.position());
        error.data_mut(self).extra_mut().error_message = Some(message.into());
        self.production.push(error.0 as i32);
    }

    /// The most recently completed marker.
    pub fn latest_done_marker(&self) -> Option<Marker> {
        self.production
            .iter()
            .rev()
            .find(|&&id| id < 0)
            .map(|&id| Marker(id.unsigned_abs()))
    }

    /// Whether errors were reported after `marker` was created.
    pub fn has_errors_after(&self, marker: Marker) -> bool {
        let Some(index) = self.index_of(marker) else {
            return false;
        };
        self.production[index + 1..].iter().any(|&id| {
            id > 0 && {
                let data = &self.markers[id as usize];
                data.kind == MarkerKind::Error || data.error_message().is_some()
            }
        })
    }

    fn allocate(&mut self, kind: MarkerKind, lexeme_index: i32) -> Marker {
        match self.free_markers.pop() {
            Some(id) => {
                let data = &mut self.markers[id as usize];
                data.kind = kind;
                data.lexeme_index = lexeme_index;
                data.done_lexeme = -1;
                data.element_type = None;
                data.collapsed = false;
                data.extra = None;
                Marker(id)
            }
            None => {
                self.markers.push(MarkerData::new(kind, lexeme_index));
                Marker((self.markers.len() - 1) as u32)
            }
        }
    }

    fn free(&mut self, marker: Marker) {
        marker.data_mut(self).lexeme_index = -1;
        self.free_markers.push(marker.0);
    }

    fn index_of(&self, marker: Marker) -> Option<usize> {
        let id = marker.0 as i32;
        let index = self.production.iter().rposition(|&entry| entry == id);
        if index.is_none() {
            tracing::error!("dropped or rolled-back marker");
        }
        index
    }

    fn add_before(&mut self, marker: Marker, anchor: Marker) {
        let index = self.index_of(anchor).unwrap_or(self.production.len());
        self.production.insert(index, marker.0 as i32);
    }

    fn rollback_to(&mut self, marker: Marker) {
        let lexeme_index = marker.data(self).lexeme_index;
        debug_assert!(lexeme_index >= 0, "the marker is already disposed");
        let lexeme_index = usize::try_from(lexeme_index).unwrap_or(0);
        while let Some(&(index, kind)) = self.types_to_restore_on_rollback.last()
            && index >= lexeme_index
        {
            self.lex_types[index] = kind;
            self.types_to_restore_on_rollback.pop();
        }
        self.current_lexeme = lexeme_index;
        self.token_type_checked = true;
        let Some(index) = self.index_of(marker) else {
            return;
        };
        for position in index..self.production.len() {
            let id = self.production[position];
            if id > 0 {
                self.free(Marker(id as u32));
            }
        }
        self.production.truncate(index);
    }

    fn process_done(
        &mut self,
        marker: Marker,
        error_message: Option<String>,
        before: Option<Marker>,
    ) {
        if marker.data(self).is_done() {
            tracing::error!("marker already done");
            return;
        }
        if error_message.is_some() {
            marker.data_mut(self).extra_mut().error_message = error_message;
        }
        let done_lexeme = match before {
            Some(before) => before.data(self).lexeme_index,
            None => self.position(),
        };
        let data = marker.data(self);
        let left_bound = data
            .element_type
            .is_some_and(|kind| self.config.left_bound_kinds.contains(kind));
        if left_bound && self.is_empty(data.lexeme_index, done_lexeme) {
            marker.set_custom_edge_token_binders(self, Some(DEFAULT_RIGHT_BINDER), None);
        }
        marker.data_mut(self).done_lexeme = done_lexeme;
        let index = match before {
            Some(before) => self.index_of(before).unwrap_or(self.production.len()),
            None => self.production.len(),
        };
        self.production.insert(index, -(marker.0 as i32));
    }

    fn is_empty(&self, start: i32, end: i32) -> bool {
        let start = usize::try_from(start).unwrap_or(0);
        let end = usize::try_from(end).unwrap_or(0).min(self.lex_types.len());
        self.lex_types.get(start..end).is_none_or(|kinds| {
            kinds
                .iter()
                .all(|&kind| self.is_whitespace_or_comment(kind))
        })
    }

    /// Builds the green tree from the production list. Tokens not covered by the root marker
    /// still end up in the root node, so the tree is always lossless.
    pub fn build_tree(mut self) -> GreenNode {
        let Some(&root_id) = self.production.first().filter(|&&id| id > 0) else {
            tracing::error!("parser produced no markers");
            return self.flat_tree();
        };
        let root = Marker(root_id as u32);
        if !root.is_done(&self) {
            tracing::error!("root marker is not done");
            let error_kind = self.config.error_kind;
            root.done(&mut self, error_kind);
        }
        self.token_type_checked = true;
        self.balance_white_spaces();
        let mut builder = GreenNodeBuilder::new();
        let mut current_token = 0;
        let mut last_error_index = -1;
        let mut depth = 0usize;
        let mut index = 0;
        while index < self.production.len() {
            let id = self.production[index];
            index += 1;
            let marker = Marker(id.unsigned_abs());
            let data = marker.data(&self);
            if id > 0 && data.kind == MarkerKind::Error {
                if data.lexeme_index != last_error_index {
                    last_error_index = data.lexeme_index;
                    current_token =
                        self.insert_leaves(&mut builder, current_token, data.lexeme_index);
                    let message = data.error_message().unwrap_or_default().to_owned();
                    builder.push(GreenNode::new_error(self.config.error_kind, message, []));
                }
            } else if id > 0 {
                let kind = data.element_type.unwrap_or(self.config.error_kind);
                let start = if marker == root { 0 } else { data.lexeme_index };
                current_token = self.insert_leaves(&mut builder, current_token, start);
                if data.collapsed && marker != root {
                    current_token = self.collapse_leaves(&mut builder, marker);
                    while index < self.production.len() && self.production[index] != -id {
                        let inner = self.production[index];
                        let inner_data = &self.markers[inner.unsigned_abs() as usize];
                        if inner > 0 && inner_data.kind == MarkerKind::Error {
                            last_error_index = inner_data.lexeme_index;
                        }
                        index += 1;
                    }
                    index += 1;
                    continue;
                }
                match data.error_message() {
                    Some(message) if kind == self.config.error_kind => {
                        builder.start_error_node(kind, message)
                    }
                    _ => builder.start_node(kind),
                }
                depth += 1;
            } else {
                let end = if marker == root {
                    self.lex_types.len() as i32
                } else {
                    data.done_lexeme
                };
                current_token = self.insert_leaves(&mut builder, current_token, end);
                if depth == 0 {
                    tracing::error!("unbalanced markers");
                    continue;
                }
                builder.finish_node();
                depth -= 1;
                if marker == root {
                    break;
                }
            }
        }
        if depth != 0 {
            tracing::error!("unbalanced markers");
        }
        if current_token < self.lex_types.len() {
            tracing::error!("tokens were not inserted into the tree");
        }
        match builder.finish() {
            Some(tree) => tree,
            None => {
                tracing::error!("parser produced several roots");
                self.flat_tree()
            }
        }
    }

    fn flat_tree(&self) -> GreenNode {
        let mut builder = GreenNodeBuilder::new();
        builder.start_node(self.config.error_kind);
        self.insert_leaves(&mut builder, 0, self.lex_types.len() as i32);
        builder.finish_node();
        builder
            .finish()
            .unwrap_or_else(|| GreenNode::new(self.config.error_kind, []))
    }

    fn insert_leaves(&self, builder: &mut GreenNodeBuilder, current: usize, last: i32) -> usize {
        let last = usize::try_from(last).unwrap_or(0).min(self.lex_types.len());
        for index in current..last {
            let start = self.lex_starts[index] as usize;
            let end = self.lex_starts[index + 1] as usize;
            if start < end {
                builder.token(self.lex_types[index], &self.text[start..end]);
            }
        }
        current.max(last)
    }

    fn collapse_leaves(&self, builder: &mut GreenNodeBuilder, marker: Marker) -> usize {
        let data = marker.data(self);
        let first = usize::try_from(data.lexeme_index).unwrap_or(0);
        let last = usize::try_from(data.done_lexeme)
            .unwrap_or(first)
            .clamp(first, self.lex_types.len());
        let start = self.lex_starts[first] as usize;
        let end = self.lex_starts[last] as usize;
        let text = &self.text[start..end];
        let kind = data.element_type.unwrap_or(self.config.error_kind);
        match self.config.lazy_parser {
            Some(parser) if self.config.lazy_kinds.contains(kind) => {
                let lexemes = (first..last).map(|index| {
                    let len = self.lex_starts[index + 1] - self.lex_starts[index];
                    (self.lex_types[index], TextSize::new(len))
                });
                builder.push(GreenNode::new_lazy(kind, text, lexemes, parser));
            }
            _ => builder.token(kind, text),
        }
        last
    }

    fn balance_white_spaces(&mut self) {
        let mut last_index = 0;
        let count = self.lex_types.len() as i32;
        for production_index in 1..self.production.len().saturating_sub(1) {
            let id = self.production[production_index];
            let done = id < 0;
            let marker = Marker(id.unsigned_abs());
            let data = marker.data(self);
            if !done && data.kind == MarkerKind::Start && !data.is_done() {
                tracing::error!("unbalanced markers: marker is not done");
            }
            let binder = data.binder(done);
            let mut lexeme_index = data.lexeme_index(done);
            let recursive = binder.is_recursive();
            let prev_production_lex_index = if recursive {
                0
            } else {
                let prev_id = self.production[production_index - 1];
                self.markers[prev_id.unsigned_abs() as usize].lexeme_index(prev_id < 0)
            };
            let mut ws_start = lexeme_index.max(last_index);
            while ws_start > prev_production_lex_index
                && self.is_whitespace_or_comment(self.lex_types[(ws_start - 1) as usize])
            {
                ws_start -= 1;
            }
            let ws_end = self
                .shift_over_whitespace_forward(usize::try_from(lexeme_index).unwrap_or(0))
                as i32;
            if ws_start != ws_end {
                let (start, end) = (ws_start as usize, ws_end as usize);
                let at_end = ws_start == 0 || ws_end == count;
                let getter = TokenTextGetter {
                    text: &self.text,
                    starts: &self.lex_starts[start..=end],
                };
                let tokens = &self.lex_types[start..end];
                let position = binder
                    .edge_position(tokens, at_end, &getter)
                    .min(tokens.len());
                lexeme_index = ws_start + position as i32;
                marker.data_mut(self).set_lexeme_index(lexeme_index, done);
                if recursive {
                    self.confine_markers_to_max_lexeme(production_index, lexeme_index);
                }
            } else if lexeme_index < ws_start {
                lexeme_index = ws_start;
                marker.data_mut(self).set_lexeme_index(lexeme_index, done);
            }
            last_index = lexeme_index;
        }
    }

    fn confine_markers_to_max_lexeme(&mut self, markers_before: usize, lexeme_index: i32) {
        for index in (2..markers_before).rev() {
            let id = self.production[index];
            let done = id < 0;
            let data = &mut self.markers[id.unsigned_abs() as usize];
            if data.lexeme_index(done) < lexeme_index {
                break;
            }
            data.set_lexeme_index(lexeme_index, done);
        }
    }
}

/// Grammar-Kit's `GeneratedParserUtilBase` runtime used by generated parsers.
impl PsiBuilder {
    pub fn current_position(&self) -> i32 {
        self.position()
    }

    #[inline]
    pub fn recursion_guard(&mut self, level: i32, func_name: &str) -> bool {
        if level > MAX_RECURSION_LEVEL {
            self.report_recursion_limit(func_name);
            return false;
        }
        true
    }

    #[cold]
    fn report_recursion_limit(&mut self, func_name: &str) {
        let marker = self.mark();
        marker.error(
            self,
            format!("Maximum recursion level ({MAX_RECURSION_LEVEL}) reached in '{func_name}'"),
        );
    }

    pub fn empty_element_parsed_guard(&mut self, func_name: &str, position: i32) -> bool {
        if position == self.position() {
            let offset = self.current_offset();
            self.error(format!(
                "Empty element parsed in '{func_name}' at offset {offset}"
            ));
            return false;
        }
        true
    }

    pub fn left_marker_is(&self, kind: RawSyntaxKind) -> bool {
        self.latest_done_marker()
            .is_some_and(|marker| marker.token_type(self) == Some(kind))
    }

    fn consume_tokens_impl(&mut self, smart: bool, pin: i32, tokens: &[RawSyntaxKind]) -> bool {
        let mut result = true;
        let mut pinned = false;
        for (index, &token) in tokens.iter().enumerate() {
            if pin > 0 && index as i32 == pin {
                pinned = result;
            }
            if result || pinned {
                let fast = smart && index == 0;
                let consumed = if fast {
                    self.consume_token_fast(token)
                } else {
                    self.consume_token(token)
                };
                if !consumed {
                    result = false;
                    if pin < 0 || pinned {
                        self.report_error_at_current_frame(false);
                    }
                }
            }
        }
        pinned || result
    }

    pub fn consume_tokens(&mut self, pin: i32, tokens: &[RawSyntaxKind]) -> bool {
        self.consume_tokens_impl(false, pin, tokens)
    }

    pub fn consume_tokens_smart(&mut self, pin: i32, tokens: &[RawSyntaxKind]) -> bool {
        self.consume_tokens_impl(true, pin, tokens)
    }

    pub fn parse_tokens(&mut self, pin: i32, tokens: &[RawSyntaxKind]) -> bool {
        self.parse_tokens_impl(false, pin, tokens)
    }

    pub fn parse_tokens_smart(&mut self, pin: i32, tokens: &[RawSyntaxKind]) -> bool {
        self.parse_tokens_impl(true, pin, tokens)
    }

    fn parse_tokens_impl(&mut self, smart: bool, pin: i32, tokens: &[RawSyntaxKind]) -> bool {
        let marker = self.mark();
        let result = self.consume_tokens_impl(smart, pin, tokens);
        if result {
            marker.drop(self);
        } else {
            marker.rollback_to(self);
        }
        result
    }

    pub fn consume_token(&mut self, kind: RawSyntaxKind) -> bool {
        self.add_variant_smart(VariantObject::Token(kind));
        self.consume_token_fast(kind)
    }

    pub fn consume_token_smart(&mut self, kind: RawSyntaxKind) -> bool {
        self.consume_token_fast(kind)
    }

    pub fn consume_token_fast(&mut self, kind: RawSyntaxKind) -> bool {
        if self.next_token_is_fast(kind) {
            self.advance_lexer();
            return true;
        }
        false
    }

    /// Consumes the tokens spelling `text` exactly.
    pub fn consume_token_text(&mut self, text: &'static str) -> bool {
        self.add_variant_smart(VariantObject::Text(text));
        self.consume_token_text_fast(text)
    }

    pub fn consume_token_text_smart(&mut self, text: &'static str) -> bool {
        self.consume_token_text_fast(text)
    }

    pub fn consume_token_text_fast(&mut self, text: &str) -> bool {
        let count = self.next_token_text_count(text);
        if count > 0 {
            for _ in 0..count {
                self.advance_lexer();
            }
            return true;
        }
        false
    }

    pub fn consume_token_set(&mut self, tokens: TokenSet) -> bool {
        self.eof();
        if !self.state.suppress_errors && self.state.predicate_count < 2 {
            for kind in tokens.iter() {
                self.add_variant(VariantObject::Token(kind));
            }
        }
        self.consume_token_set_fast(tokens)
    }

    pub fn consume_token_set_smart(&mut self, tokens: TokenSet) -> bool {
        self.consume_token_set_fast(tokens)
    }

    pub fn consume_token_set_fast(&mut self, tokens: TokenSet) -> bool {
        if self.next_token_in_set_fast(tokens) {
            self.advance_lexer();
            return true;
        }
        false
    }

    pub fn next_token_is_fast(&mut self, kind: RawSyntaxKind) -> bool {
        self.token_type() == Some(kind)
    }

    pub fn next_token_is_any_fast(&mut self, kinds: &[RawSyntaxKind]) -> bool {
        self.token_type().is_some_and(|kind| kinds.contains(&kind))
    }

    pub fn next_token_in_set_fast(&mut self, tokens: TokenSet) -> bool {
        self.token_type().is_some_and(|kind| tokens.contains(kind))
    }

    pub fn next_token_is_smart(&mut self, kind: RawSyntaxKind) -> bool {
        self.next_token_is_fast(kind)
    }

    pub fn next_token_is_any_smart(&mut self, kinds: &[RawSyntaxKind]) -> bool {
        self.next_token_is_any_fast(kinds)
    }

    /// Checks the current token against `kinds`, recording either `frame_name` or the kinds as
    /// expected variants for error messages.
    pub fn next_token_is_any(
        &mut self,
        frame_name: Option<&'static str>,
        kinds: &[RawSyntaxKind],
    ) -> bool {
        let track = !self.state.suppress_errors
            && self.state.predicate_count < 2
            && self.state.predicate_sign;
        if !track {
            return self.next_token_is_any_fast(kinds);
        }
        let token_type = self.token_type();
        match frame_name.filter(|name| !name.is_empty()) {
            Some(name) => {
                let position = self.position();
                self.add_variant_inner(position, VariantObject::Text(name));
            }
            None => {
                for &kind in kinds {
                    self.add_variant(VariantObject::Token(kind));
                }
            }
        }
        token_type.is_some_and(|token_type| kinds.contains(&token_type))
    }

    pub fn next_token_is(&mut self, kind: RawSyntaxKind) -> bool {
        self.add_variant_smart(VariantObject::Token(kind));
        self.next_token_is_fast(kind)
    }

    pub fn next_token_is_text(&mut self, text: &'static str) -> bool {
        self.add_variant_smart(VariantObject::Text(text));
        self.next_token_text_count(text) > 0
    }

    /// The number of lexemes spelling `text` at the current position, 0 if the text does not
    /// match and a negative number if it ends inside a lexeme.
    pub fn next_token_text_count(&mut self, text: &str) -> i32 {
        let offset = self.current_offset().raw() as usize;
        let end_offset = offset + text.len();
        let actual = self
            .text
            .get(offset..end_offset.min(self.text.len()))
            .unwrap_or_default();
        let matches = if self.config.case_sensitive {
            actual == text
        } else {
            actual.eq_ignore_ascii_case(text)
        };
        if !matches {
            return 0;
        }
        let mut count = 0;
        loop {
            count += 1;
            let next_offset = self.raw_token_type_start(count);
            if next_offset > end_offset as i64 {
                return -count;
            }
            if next_offset == end_offset as i64 {
                return count;
            }
        }
    }

    pub fn add_variant_text(&mut self, text: &'static str) {
        self.add_variant(VariantObject::Text(text));
    }

    fn add_variant_smart(&mut self, object: VariantObject) {
        self.eof();
        if !self.state.suppress_errors && self.state.predicate_count < 2 {
            self.add_variant(object);
        }
    }

    fn add_variant(&mut self, object: VariantObject) {
        self.eof();
        let position = self.position();
        self.add_variant_inner(position, object);
    }

    fn add_variant_inner(&mut self, position: i32, object: VariantObject) {
        let variant = Variant { position, object };
        if self.state.predicate_sign {
            ErrorState::push_variant(&mut self.state.variants, variant);
            if let Some(frame) = self.state.frames.last_mut()
                && frame.last_variant_at < position
            {
                frame.last_variant_at = position;
            }
        } else {
            ErrorState::push_variant(&mut self.state.unexpected, variant);
        }
    }

    fn was_auto_skipped(&self, steps: i32) -> bool {
        (1..=steps).all(|step| {
            self.raw_lookup(-step)
                .is_some_and(|kind| self.is_whitespace_or_comment(kind))
        })
    }

    /// Enters a section without a frame, the simple form of `enter_section_`.
    pub fn enter_section_simple(&mut self) -> Marker {
        self.report_frame_error();
        self.state.level += 1;
        self.mark()
    }

    pub fn exit_section_simple(
        &mut self,
        marker: Marker,
        element_type: Option<RawSyntaxKind>,
        result: bool,
    ) {
        match self.state.frames.pop() {
            Some(mut frame) => {
                self.close_marker_impl(Some(&mut frame), Some(marker), element_type, result);
                self.state.frames.push(frame);
            }
            None => self.close_marker_impl(None, Some(marker), element_type, result),
        }
        self.run_hooks_impl(if result { element_type } else { None });
        self.state.level -= 1;
    }

    pub fn enter_section(
        &mut self,
        level: i32,
        modifiers: Modifiers,
        element_type: Option<RawSyntaxKind>,
        frame_name: Option<&'static str>,
    ) -> Marker {
        self.report_frame_error();
        let marker = self.mark();
        self.enter_section_impl(level, modifiers, element_type, frame_name);
        marker
    }

    fn enter_section_impl(
        &mut self,
        level: i32,
        modifiers: Modifiers,
        element_type: Option<RawSyntaxKind>,
        frame_name: Option<&'static str>,
    ) {
        self.state.level += 1;
        let mut frame = Frame {
            element_type,
            offset: self.current_offset(),
            position: self.position(),
            level,
            modifiers,
            name: frame_name,
            variant_count: self.state.variants.len(),
            error_reported_at: -1,
            last_variant_at: -1,
            left_marker: None,
        };
        if modifiers.intersects(Modifiers::LEFT | Modifiers::LEFT_INNER) {
            let left = self.latest_done_marker();
            if left.is_some() && !self.state.frames.is_empty() {
                frame.left_marker = left;
            }
        }
        self.state.frames.push(frame);
        if modifiers.contains(Modifiers::AND) {
            if self.state.predicate_count == 0 && !self.state.predicate_sign {
                tracing::error!("incorrect false predicate sign");
            }
            self.state.predicate_count += 1;
        } else if modifiers.contains(Modifiers::NOT) {
            self.state.predicate_sign =
                self.state.predicate_count != 0 && !self.state.predicate_sign;
            self.state.predicate_count += 1;
        }
    }

    pub fn exit_section(
        &mut self,
        level: i32,
        marker: Option<Marker>,
        element_type: Option<RawSyntaxKind>,
        result: bool,
        pinned: bool,
        eat_more: Option<Parser<'_>>,
    ) {
        let frame = self.state.frames.pop();
        let element_type = frame
            .as_ref()
            .and_then(|frame| frame.element_type)
            .or(element_type);
        let mut frame = match frame {
            Some(frame) if frame.level == level => frame,
            mut frame => {
                tracing::error!("unbalanced error section: got {frame:?}, expected level {level}");
                self.close_marker_impl(frame.as_mut(), marker, element_type, result);
                return;
            }
        };
        self.close_frame_impl(&mut frame, marker, element_type, result, pinned);
        self.exit_section_impl(&mut frame, element_type, result, pinned, eat_more);
        self.run_hooks_impl(if pinned || result { element_type } else { None });
        self.state.level -= 1;
    }

    pub fn register_hook(&mut self, hook: Hook) {
        self.state.hooks.push((hook, self.state.level));
    }

    fn run_hooks_impl(&mut self, element_type: Option<RawSyntaxKind>) {
        if self.state.hooks.is_empty() {
            return;
        }
        let mut marker = element_type.and_then(|_| self.latest_done_marker());
        if element_type.is_some() && marker.is_none() {
            let offset = self.current_offset();
            let error = self.mark();
            error.error(self, format!("No expected done marker at offset {offset}"));
        }
        while let Some(&(hook, level)) = self.state.hooks.last() {
            if level < self.state.level {
                break;
            }
            if level == self.state.level {
                marker = hook.run(self, marker);
            }
            self.state.hooks.pop();
        }
    }

    fn exit_section_impl(
        &mut self,
        frame: &mut Frame,
        element_type: Option<RawSyntaxKind>,
        result: bool,
        pinned: bool,
        eat_more: Option<Parser<'_>>,
    ) {
        let initial_position = self.position();
        self.replace_variants_with_name(frame, element_type, result, pinned);
        let last_error_position = if frame.last_variant_at < 0 {
            initial_position
        } else {
            frame.last_variant_at
        };
        match eat_more {
            Some(eat_more) if !self.state.suppress_errors => {
                self.state.suppress_errors = true;
                let eat_more_flag_once = !self.eof() && eat_more(self, frame.level + 1);
                let mut eat_more_flag = eat_more_flag_once
                    || !result
                        && frame.position == initial_position
                        && last_error_position > frame.position;
                let latest_done_marker = if (pinned || result)
                    && (self.state.alt_mode || element_type.is_some())
                    && eat_more_flag_once
                {
                    self.latest_extensible_done_marker()
                } else {
                    None
                };
                let mut paren_count = 0;
                while (eat_more_flag || paren_count > 0) && self.position() < last_error_position {
                    let token_type = self.token_type();
                    if let Some((left, right)) = self.config.braces {
                        if token_type == Some(left) {
                            paren_count += 1;
                        } else if token_type == Some(right) {
                            paren_count -= 1;
                        }
                    }
                    if self.position() >= last_error_position {
                        break;
                    }
                    (self.state.token_advancer)(self, frame.level + 1);
                    eat_more_flag = eat_more(self, frame.level + 1);
                }
                let mut error_reported = frame.error_reported_at == initial_position
                    || !result && frame.error_reported_at >= frame.position;
                if error_reported || eat_more_flag {
                    if !error_reported {
                        error_reported = self.report_error_impl(frame, false, true, true);
                    } else if eat_more_flag {
                        (self.state.token_advancer)(self, frame.level + 1);
                    }
                    if eat_more(self, frame.level + 1) {
                        let dummy_block = self.config.dummy_block_kind;
                        let token_advancer = self.state.token_advancer;
                        self.parse_as_tree(
                            frame.level + 1,
                            dummy_block,
                            true,
                            &token_advancer,
                            eat_more,
                        );
                    }
                } else if eat_more_flag_once
                    || !result && frame.position != self.position()
                    || frame.error_reported_at > initial_position
                {
                    error_reported = self.report_error_impl(frame, false, true, false);
                } else if !result && pinned && frame.error_reported_at < 0 {
                    error_reported =
                        self.report_error_impl(frame, element_type.is_some(), false, false);
                }
                if let Some(latest) = latest_done_marker
                    && frame.position >= latest.start_index(self)
                    && frame.position <= latest.end_index(self)
                {
                    self.extend_marker_impl(latest);
                }
                self.state.suppress_errors = false;
                if error_reported || result {
                    self.state.clear_variants(true, 0);
                    self.state.clear_variants(false, 0);
                    frame.last_variant_at = -1;
                    if frame.variant_count > 0 {
                        frame.variant_count = 0;
                        for parent in self.state.frames.iter_mut().rev() {
                            if parent.variant_count == 0 {
                                break;
                            }
                            parent.variant_count = 0;
                        }
                    }
                }
            }
            _ => {
                if !result && pinned && frame.error_reported_at < 0 {
                    if last_error_position == initial_position {
                        let inner =
                            element_type.is_some() && !frame.modifiers.contains(Modifiers::UPPER);
                        self.report_error_impl(frame, inner, false, false);
                    } else if last_error_position > initial_position {
                        frame.error_reported_at = last_error_position;
                    }
                }
            }
        }
        if let Some(parent) = self.state.frames.last_mut() {
            if parent.error_reported_at < frame.error_reported_at {
                parent.error_reported_at = frame.error_reported_at;
            }
            if parent.last_variant_at < frame.last_variant_at {
                parent.last_variant_at = frame.last_variant_at;
            }
        }
    }

    fn close_frame_impl(
        &mut self,
        frame: &mut Frame,
        mut marker: Option<Marker>,
        mut element_type: Option<RawSyntaxKind>,
        result: bool,
        pinned: bool,
    ) {
        if frame.modifiers.intersects(Modifiers::AND | Modifiers::NOT) {
            let reset_last_position = !self.state.suppress_errors
                && frame.last_variant_at < 0
                && frame.position < self.position();
            self.close_marker_impl(Some(frame), marker, None, false);
            self.state.predicate_count -= 1;
            if frame.modifiers.contains(Modifiers::NOT) {
                self.state.predicate_sign = !self.state.predicate_sign;
            }
            marker = if element_type.is_some() && marker.is_some() && (result || pinned) {
                Some(self.mark())
            } else {
                None
            };
            if reset_last_position {
                frame.last_variant_at = self.position();
            }
        }
        match (element_type, marker) {
            (Some(kind), Some(marker)) => {
                if !(result || pinned) {
                    self.close_marker_impl(Some(frame), Some(marker), None, false);
                    return;
                }
                let mut kind = kind;
                if frame.modifiers.contains(Modifiers::COLLAPSE)
                    && let Some(last) = self.latest_done_marker()
                {
                    let last_type = last.token_type(self);
                    if last.start_index(self) == frame.position
                        && last_type.is_some_and(|last_type| {
                            self.state.type_extends(self.config, last_type, kind)
                        })
                        && self.was_auto_skipped(self.position() - last.end_index(self))
                    {
                        if let Some(last_type) = last_type {
                            kind = last_type;
                        }
                        last.drop(self);
                    }
                }
                element_type = Some(kind);
                if frame.modifiers.contains(Modifiers::UPPER) {
                    marker.drop(self);
                    if let Some(parent) = self
                        .state
                        .frames
                        .iter_mut()
                        .rev()
                        .find(|parent| parent.element_type.is_some())
                    {
                        parent.element_type = element_type;
                    }
                } else if frame.modifiers.contains(Modifiers::LEFT_INNER)
                    && frame.left_marker.is_some()
                {
                    marker.done(self, kind);
                    if let Some(left) = frame.left_marker {
                        self.extend_marker_impl(left);
                    }
                } else if frame.modifiers.contains(Modifiers::LEFT) && frame.left_marker.is_some() {
                    marker.drop(self);
                    if let Some(left) = frame.left_marker {
                        let wrapper = left.precede(self);
                        wrapper.done(self, kind);
                    }
                } else {
                    if frame.level == 0 {
                        self.eof();
                    }
                    marker.done(self, kind);
                }
            }
            _ if result || pinned => {
                if let Some(marker) = marker {
                    marker.drop(self);
                }
                if frame.modifiers.contains(Modifiers::LEFT_INNER)
                    && let Some(left) = frame.left_marker
                {
                    self.extend_marker_impl(left);
                }
            }
            _ => self.close_marker_impl(Some(frame), marker, None, false),
        }
    }

    fn extend_marker_impl(&mut self, marker: Marker) {
        let precede = marker.precede(self);
        let kind = marker.token_type(self);
        if kind == Some(self.config.error_kind) {
            let message = marker.error_message(self).unwrap_or_default().to_owned();
            precede.error(self, message);
        } else if let Some(kind) = kind {
            precede.done(self, kind);
        }
        marker.drop(self);
    }

    /// Closes `marker` of a section of `frame`. The parent of `frame` is the current frame of
    /// the error state.
    fn close_marker_impl(
        &mut self,
        frame: Option<&mut Frame>,
        marker: Option<Marker>,
        element_type: Option<RawSyntaxKind>,
        result: bool,
    ) {
        let Some(marker) = marker else {
            return;
        };
        if result {
            match element_type {
                Some(kind) => marker.done(self, kind),
                None => marker.drop(self),
            }
            return;
        }
        if let Some(frame) = frame {
            let position = marker.start_index(self);
            if frame.error_reported_at > position {
                frame.error_reported_at = self
                    .state
                    .frames
                    .last()
                    .map_or(-1, |parent| parent.error_reported_at);
            }
        }
        marker.rollback_to(self);
    }

    fn replace_variants_with_name(
        &mut self,
        frame: &mut Frame,
        element_type: Option<RawSyntaxKind>,
        result: bool,
        pinned: bool,
    ) {
        let initial_position = self.position();
        let will_fail = !result && !pinned;
        let required = frame.variant_count + if element_type.is_none() { 0 } else { 2 };
        if will_fail
            && initial_position == frame.position
            && frame.last_variant_at == frame.position
            && self.state.variants.len() >= required
            && let Some(name) = frame.name
        {
            self.state.clear_variants(true, frame.variant_count);
            let variant = Variant {
                position: initial_position,
                object: VariantObject::Text(name),
            };
            ErrorState::push_variant(&mut self.state.variants, variant);
            if frame.last_variant_at < initial_position {
                frame.last_variant_at = initial_position;
            }
        }
    }

    /// Reports an error at the current position if the parser expected something there.
    pub fn report_error(&mut self, result: bool) -> bool {
        if !result {
            self.report_error_at_current_frame(false);
        }
        result
    }

    pub fn report_error_at_current_frame(&mut self, advance: bool) {
        let Some(mut frame) = self.state.frames.pop() else {
            tracing::error!("unbalanced enter/exit section call: got null");
            return;
        };
        let position = self.position();
        if frame.error_reported_at < position
            && frame.last_variant_at > -1
            && frame.last_variant_at <= position
        {
            self.report_error_impl(&mut frame, false, true, advance);
        }
        self.state.frames.push(frame);
    }

    fn latest_extensible_done_marker(&self) -> Option<Marker> {
        let &id = self.production.last()?;
        let marker = Marker(id.unsigned_abs());
        let data = marker.data(self);
        if data.collapsed || data.kind != MarkerKind::Start {
            return None;
        }
        data.element_type.map(|_| marker)
    }

    fn report_error_impl(
        &mut self,
        frame: &mut Frame,
        inner: bool,
        force: bool,
        advance: bool,
    ) -> bool {
        let position = self.position();
        let expected = self.state.expected(self.config, position, true);
        if !force && expected.is_empty() && !advance {
            return false;
        }
        let actual = self.token_text().unwrap_or_default().trim();
        let actual = if actual.chars().count() > MAX_ERROR_TOKEN_TEXT {
            let truncated: String = actual.chars().take(MAX_ERROR_TOKEN_TEXT).collect();
            format!("{truncated}...")
        } else {
            actual.to_owned()
        };
        let message = match (expected.is_empty(), actual.is_empty()) {
            (true, true) => "Unmatched input".to_owned(),
            (true, false) => format!("'{actual}' unexpected"),
            (false, true) => format!("{expected} expected"),
            (false, false) => format!("{expected} expected, got '{actual}'"),
        };
        if advance {
            let marker = self.mark();
            (self.state.token_advancer)(self, frame.level + 1);
            marker.error(self, message);
        } else if inner {
            let latest = self.latest_extensible_done_marker();
            self.error(message);
            if let Some(latest) = latest
                && frame.position >= latest.start_index(self)
                && frame.position <= latest.end_index(self)
            {
                self.extend_marker_impl(latest);
            }
        } else {
            self.error(message);
        }
        self.eof();
        frame.error_reported_at = self.position();
        true
    }

    fn report_frame_error(&mut self) {
        if self.state.suppress_errors {
            return;
        }
        let position = self.position();
        if self
            .state
            .frames
            .last()
            .is_none_or(|frame| frame.error_reported_at <= position)
        {
            return;
        }
        let Some(mut frame) = self.state.frames.pop() else {
            return;
        };
        let mut end_index = self
            .latest_done_marker()
            .map_or(position + 1, |marker| marker.end_index(self));
        while end_index <= position
            && self
                .raw_lookup(end_index - position)
                .is_some_and(|kind| self.is_whitespace_or_comment(kind))
        {
            end_index += 1;
        }
        let inner = end_index == position;
        self.eof();
        self.report_error_impl(&mut frame, inner, true, false);
        self.state.frames.push(frame);
    }

    /// Groups the tokens accepted by `parser` into balanced chunks of `chunk_type`, nesting
    /// them along braces so that the resulting tree stays shallow.
    pub fn parse_as_tree(
        &mut self,
        level: i32,
        chunk_type: RawSyntaxKind,
        check_braces: bool,
        parser: Parser<'_>,
        eat_more_condition: Parser<'_>,
    ) -> bool {
        let mut parens: VecDeque<(Marker, Option<Marker>)> = VecDeque::new();
        let mut siblings: VecDeque<(Marker, i32)> = VecDeque::new();
        let mut marker: Option<Marker> = None;
        let braces = self.config.braces.filter(|_| check_braces);
        let mut total_count = 0;
        let mut token_count = 0;
        if let Some((left_brace, _)) = braces {
            let mut token_index = -1;
            while self
                .raw_lookup(token_index)
                .is_some_and(|kind| self.config.whitespaces.contains(kind))
            {
                token_index -= 1;
            }
            let done_marker = if self.raw_lookup(token_index) == Some(left_brace) {
                self.latest_done_marker()
            } else {
                None
            };
            if let Some(done_marker) = done_marker
                && i64::from(done_marker.start_offset(self).raw())
                    == self.raw_token_type_start(token_index)
                && done_marker.token_type(self) == Some(self.config.error_kind)
            {
                let wrapper = done_marker.precede(self);
                parens.push_back((wrapper, None));
            }
        }
        let mut position = self.position();
        loop {
            let token_type = self.token_type();
            let brace_token = braces.filter(|&(left, right)| {
                token_type == Some(left) || token_type == Some(right) && !parens.is_empty()
            });
            if let Some((left_brace, right_brace)) = brace_token {
                if let Some(chunk) = marker.take() {
                    chunk.done(self, chunk_type);
                    siblings.push_front((chunk, 1));
                    token_count = 0;
                }
                if token_type == Some(left_brace) {
                    let previous = siblings.front().map(|&(sibling, _)| sibling);
                    let open = self.mark();
                    parens.push_front((open, previous));
                }
                self.check_siblings(chunk_type, &parens, &mut siblings);
                (self.state.token_advancer)(self, level);
                if token_type == Some(right_brace)
                    && let Some((open, previous)) = parens.pop_front()
                {
                    open.done(self, chunk_type);
                    while siblings
                        .front()
                        .is_some_and(|&(sibling, _)| Some(sibling) != previous)
                    {
                        siblings.pop_front();
                    }
                    siblings.push_front((open, 1));
                    self.check_siblings(chunk_type, &parens, &mut siblings);
                }
            } else {
                if marker.is_none() {
                    let chunk = self.mark();
                    chunk.set_custom_edge_token_binders(self, Some(GREEDY_LEFT_BINDER), None);
                    marker = Some(chunk);
                }
                let result = (!parens.is_empty() || eat_more_condition(self, level + 1))
                    && parser(self, level + 1);
                if !result {
                    break;
                }
                token_count += 1;
                total_count += 1;
            }
            if token_count >= MAX_CHILDREN_IN_TREE {
                if let Some(chunk) = marker.take() {
                    chunk.done(self, chunk_type);
                    siblings.push_front((chunk, 1));
                    self.check_siblings(chunk_type, &parens, &mut siblings);
                }
                token_count = 0;
            }
            if !self.empty_element_parsed_guard("parseAsTree", position) {
                break;
            }
            position = self.position();
        }
        if let Some(chunk) = marker {
            chunk.drop(self);
        }
        for (open, _) in parens {
            open.drop(self);
        }
        total_count != 0
    }

    fn check_siblings(
        &mut self,
        chunk_type: RawSyntaxKind,
        parens: &VecDeque<(Marker, Option<Marker>)>,
        siblings: &mut VecDeque<(Marker, i32)>,
    ) {
        let paren_start = parens.front().and_then(|&(_, previous)| previous);
        while let Some(&(_, rating)) = siblings.front() {
            let mut count = 0;
            let mut chunk_start = None;
            for &(sibling, sibling_rating) in siblings.iter() {
                if sibling_rating != rating || Some(sibling) == paren_start {
                    return;
                }
                count += 1;
                if count >= MAX_CHILDREN_IN_TREE {
                    chunk_start = Some(sibling);
                    break;
                }
            }
            let Some(chunk_start) = chunk_start else {
                return;
            };
            let parent = chunk_start.precede(self);
            parent.set_custom_edge_token_binders(self, Some(GREEDY_LEFT_BINDER), None);
            siblings.drain(..count);
            parent.done(self, chunk_type);
            siblings.push_front((parent, rating + 1));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::green::GreenLazyNode;
    use crate::green::tests::{
        BLOCK, COMMA, COMMENT, ERROR, IDENT, ITEM, LBRACE, LIST, NUMBER, RBRACE, ROOT, WHITESPACE,
    };
    use crate::red::SyntaxNode;

    const DUMMY: RawSyntaxKind = RawSyntaxKind(105);

    fn kind_name(kind: RawSyntaxKind) -> &'static str {
        match kind {
            IDENT => "identifier",
            WHITESPACE => "WHITE_SPACE",
            COMMA => ",",
            LBRACE => "{",
            RBRACE => "}",
            COMMENT => "COMMENT",
            NUMBER => "NUMBER",
            ROOT => "ROOT",
            LIST => "LIST",
            ITEM => "ITEM",
            ERROR => "ERROR",
            BLOCK => "BLOCK",
            DUMMY => "DUMMY",
            _ => "?",
        }
    }

    fn lex(text: &str) -> Vec<(RawSyntaxKind, TextSize)> {
        let mut lexemes = Vec::new();
        let mut rest = text;
        while let Some(first) = rest.chars().next() {
            let (kind, len) = match first {
                '/' if rest.starts_with("//") => (COMMENT, rest.find('\n').unwrap_or(rest.len())),
                ' ' | '\n' => (
                    WHITESPACE,
                    rest.find(|c| c != ' ' && c != '\n').unwrap_or(rest.len()),
                ),
                ',' => (COMMA, 1),
                '{' => (LBRACE, 1),
                '}' => (RBRACE, 1),
                c if c.is_ascii_digit() => (
                    NUMBER,
                    rest.find(|c: char| !c.is_ascii_digit())
                        .unwrap_or(rest.len()),
                ),
                _ => (
                    IDENT,
                    rest.find(|c: char| !c.is_alphabetic())
                        .unwrap_or(rest.len())
                        .max(1),
                ),
            };
            lexemes.push((kind, TextSize::new(len as u32)));
            rest = &rest[len..];
        }
        lexemes
    }

    fn parse_lazy_block(lazy: &GreenLazyNode) -> Option<GreenNode> {
        let mut builder = PsiBuilder::new(&CONFIG, lazy.text(), lazy.lexemes().iter().copied());
        let root = builder.mark();
        while !builder.eof() {
            if builder.token_type() == Some(IDENT) {
                let item = builder.mark();
                builder.advance_lexer();
                item.done(&mut builder, ITEM);
            } else {
                builder.advance_lexer();
            }
        }
        root.done(&mut builder, lazy.kind());
        Some(builder.build_tree())
    }

    static CONFIG: PsiBuilderConfig = PsiBuilderConfig {
        whitespaces: TokenSet::new(&[WHITESPACE]),
        comments: TokenSet::new(&[COMMENT]),
        error_kind: ERROR,
        dummy_block_kind: DUMMY,
        braces: Some((LBRACE, RBRACE)),
        left_bound_kinds: TokenSet::EMPTY,
        lazy_kinds: TokenSet::new(&[BLOCK]),
        lazy_parser: Some(parse_lazy_block),
        extends_sets: &[],
        case_sensitive: true,
        token_name: kind_name,
    };

    fn builder(text: &str) -> PsiBuilder {
        PsiBuilder::new(&CONFIG, text, lex(text))
    }

    fn dump(green: GreenNode) -> String {
        SyntaxNode::new_detached(green).debug_dump(&|kind| kind_name(kind).to_owned())
    }

    fn item(builder: &mut PsiBuilder) -> Marker {
        let marker = builder.mark();
        builder.advance_lexer();
        marker.done(builder, ITEM);
        marker
    }

    #[test]
    fn trivia_stays_outside_by_default() {
        let text = " a // c\n b ";
        let mut b = builder(text);
        let root = b.mark();
        item(&mut b);
        item(&mut b);
        assert!(b.eof());
        root.done(&mut b, ROOT);
        let tree = b.build_tree();
        assert_eq!(tree.text(), text);
        assert_eq!(
            dump(tree),
            r#"ROOT@0..11
  WHITE_SPACE@0..1 " "
  ITEM@1..2
    identifier@1..2 "a"
  WHITE_SPACE@2..3 " "
  COMMENT@3..7 "// c"
  WHITE_SPACE@7..9 "\n "
  ITEM@9..10
    identifier@9..10 "b"
  WHITE_SPACE@10..11 " "
"#
        );
    }

    static LEADING_COMMENTS: LeadingCommentsBinder =
        LeadingCommentsBinder(TokenSet::new(&[COMMENT]));
    static TRAILING_COMMENTS: TrailingCommentsBinder =
        TrailingCommentsBinder(TokenSet::new(&[COMMENT]));

    #[test]
    fn custom_edge_binders() {
        let mut b = builder("a // x\n // y\n b");
        let root = b.mark();
        let first = item(&mut b);
        first.set_custom_edge_token_binders(&mut b, None, Some(&TRAILING_COMMENTS));
        let second = item(&mut b);
        second.set_custom_edge_token_binders(&mut b, Some(&LEADING_COMMENTS), None);
        root.done(&mut b, ROOT);
        assert_eq!(
            dump(b.build_tree()),
            r#"ROOT@0..15
  ITEM@0..12
    identifier@0..1 "a"
    WHITE_SPACE@1..2 " "
    COMMENT@2..6 "// x"
    WHITE_SPACE@6..8 "\n "
    COMMENT@8..12 "// y"
  WHITE_SPACE@12..14 "\n "
  ITEM@14..15
    identifier@14..15 "b"
"#
        );

        let mut b = builder("a // x\n // y\n b");
        let root = b.mark();
        item(&mut b);
        let second = item(&mut b);
        second.set_custom_edge_token_binders(&mut b, Some(&LEADING_COMMENTS), None);
        root.done(&mut b, ROOT);
        let tree = SyntaxNode::new_detached(b.build_tree());
        let second = tree.children().nth(1).unwrap();
        assert_eq!(second.text(), "// x\n // y\n b");
    }

    #[test]
    fn adjacent_line_comments_style_binder() {
        fn binder(tokens: &[RawSyntaxKind], _: bool, getter: &TokenTextGetter<'_>) -> usize {
            let mut candidate = tokens.len();
            for (index, &kind) in tokens.iter().enumerate() {
                if kind == COMMENT {
                    candidate = candidate.min(index);
                }
                if kind == WHITESPACE && getter.get(index).contains("\n\n") {
                    candidate = tokens.len();
                }
            }
            candidate
        }
        static ADJACENT: Binder = &binder;
        let mut b = builder("a\n// detached\n\n// attached\nb");
        let root = b.mark();
        item(&mut b);
        let second = item(&mut b);
        second.set_custom_edge_token_binders(&mut b, Some(ADJACENT), None);
        root.done(&mut b, ROOT);
        let tree = SyntaxNode::new_detached(b.build_tree());
        assert_eq!(tree.children().nth(1).unwrap().text(), "// attached\nb");
    }

    #[test]
    fn rollback_restores_lexer_and_productions() {
        let mut b = builder("a, b");
        let root = b.mark();
        let attempt = b.mark();
        item(&mut b);
        b.advance_lexer();
        assert_eq!(b.token_type(), Some(IDENT));
        b.remap_current_token_and_restore_on_rollback(NUMBER);
        assert_eq!(b.token_type(), Some(NUMBER));
        b.error("dropped");
        assert!(b.has_errors_after(attempt));
        attempt.rollback_to(&mut b);
        assert_eq!(b.token_type(), Some(IDENT));
        assert_eq!(b.current_offset(), TextSize::new(0));
        assert_eq!(b.latest_done_marker(), None);
        b.advance_lexer();
        b.advance_lexer();
        assert_eq!(b.token_type(), Some(IDENT));
        b.remap_current_token(NUMBER);
        b.advance_lexer();
        root.done(&mut b, ROOT);
        assert_eq!(
            dump(b.build_tree()),
            r#"ROOT@0..4
  identifier@0..1 "a"
  ,@1..2 ","
  WHITE_SPACE@2..3 " "
  NUMBER@3..4 "b"
"#
        );
    }

    #[test]
    fn precede_wraps_done_marker() {
        let mut b = builder("a, b");
        let root = b.mark();
        let first = item(&mut b);
        let list = first.precede(&mut b);
        assert!(b.consume_token(COMMA));
        item(&mut b);
        list.done(&mut b, LIST);
        assert_eq!(b.latest_done_marker(), Some(list));
        assert_eq!(list.token_type(&b), Some(LIST));
        assert_eq!(list.start_offset(&b), TextSize::new(0));
        assert_eq!(list.end_offset(&b), TextSize::new(4));
        assert_eq!(list.text(&b), Some("a, b"));
        assert!(b.left_marker_is(LIST));
        root.done(&mut b, ROOT);
        assert_eq!(
            dump(b.build_tree()),
            r#"ROOT@0..4
  LIST@0..4
    ITEM@0..1
      identifier@0..1 "a"
    ,@1..2 ","
    WHITE_SPACE@2..3 " "
    ITEM@3..4
      identifier@3..4 "b"
"#
        );
    }

    #[test]
    fn drop_keeps_children() {
        let mut b = builder("a b");
        let root = b.mark();
        let outer = b.mark();
        item(&mut b);
        outer.done(&mut b, LIST);
        outer.drop(&mut b);
        let dropped = b.mark();
        item(&mut b);
        dropped.drop(&mut b);
        root.done(&mut b, ROOT);
        let tree = SyntaxNode::new_detached(b.build_tree());
        let kinds: Vec<_> = tree.children().map(|child| child.kind()).collect();
        assert_eq!(kinds, [ITEM, ITEM]);
    }

    #[test]
    fn collapse_and_lazy_nodes() {
        let mut b = builder("1,2 { a { b } } c");
        let root = b.mark();
        let number = b.mark();
        for _ in 0..3 {
            b.advance_lexer();
        }
        number.collapse(&mut b, NUMBER);
        let block = b.mark();
        let mut depth = 0;
        loop {
            match b.token_type() {
                Some(LBRACE) => depth += 1,
                Some(RBRACE) => depth -= 1,
                _ => {}
            }
            b.advance_lexer();
            if depth == 0 {
                break;
            }
        }
        block.collapse(&mut b, BLOCK);
        assert!(block.is_collapsed(&b));
        item(&mut b);
        root.done(&mut b, ROOT);
        let green = b.build_tree();
        let lazy = green.children()[2].element.as_node().unwrap().clone();
        assert!(lazy.is_unparsed_lazy());
        assert_eq!(lazy.text(), "{ a { b } }");
        let tree = SyntaxNode::new_detached(green);
        assert_eq!(
            tree.debug_dump(&|kind| kind_name(kind).to_owned()),
            r#"ROOT@0..17
  NUMBER@0..3 "1,2"
  WHITE_SPACE@3..4 " "
  BLOCK@4..15
    {@4..5 "{"
    WHITE_SPACE@5..6 " "
    ITEM@6..7
      identifier@6..7 "a"
    WHITE_SPACE@7..8 " "
    {@8..9 "{"
    WHITE_SPACE@9..10 " "
    ITEM@10..11
      identifier@10..11 "b"
    WHITE_SPACE@11..12 " "
    }@12..13 "}"
    WHITE_SPACE@13..14 " "
    }@14..15 "}"
  WHITE_SPACE@15..16 " "
  ITEM@16..17
    identifier@16..17 "c"
"#
        );
        assert!(!lazy.is_unparsed_lazy());
    }

    #[test]
    fn errors_become_error_nodes() {
        let mut b = builder("a } b");
        let root = b.mark();
        item(&mut b);
        b.error("first");
        b.error("deduplicated");
        let error = b.mark();
        b.advance_lexer();
        error.error(&mut b, "unexpected '}'");
        let list = b.mark();
        let last = item(&mut b);
        list.done_before_with_error(&mut b, LIST, last, "nothing before");
        root.done(&mut b, ROOT);
        assert_eq!(
            dump(b.build_tree()),
            r#"ROOT@0..5
  ITEM@0..1
    identifier@0..1 "a"
  ERROR@1..1 "first"
  WHITE_SPACE@1..2 " "
  ERROR@2..3 "unexpected '}'"
    }@2..3 "}"
  WHITE_SPACE@3..4 " "
  LIST@4..4
    ERROR@4..4 "nothing before"
  ITEM@4..5
    identifier@4..5 "b"
"#
        );
    }

    #[test]
    fn lookahead_and_raw_access() {
        let mut b = builder("a /* */ , b");
        assert_eq!(b.token_type(), Some(IDENT));
        assert_eq!(b.token_text(), Some("a"));
        assert_eq!(b.look_ahead(1), Some(IDENT));
        b.advance_lexer();
        assert_eq!(b.raw_lookup(0), Some(WHITESPACE));
        assert_eq!(b.token_type(), Some(IDENT));
        assert_eq!(b.raw_lookup(-1), Some(WHITESPACE));
        assert_eq!(b.raw_lookup(-100), None);
        assert_eq!(b.raw_token_type_start(-100), -1);
        assert_eq!(b.current_offset(), TextSize::new(2));
        b.advance_to_eof();
        assert!(b.eof());
        assert_eq!(b.token_type(), None);
        assert_eq!(b.token_text(), None);
        assert_eq!(b.current_offset(), TextSize::of(b.original_text()));
        assert_eq!(b.raw_token_type_start(1), b.original_text().len() as i64);
    }

    #[test]
    fn consume_token_text_spans_lexemes() {
        let mut b = builder("a, b");
        assert_eq!(b.next_token_text_count("a,"), 2);
        assert_eq!(b.next_token_text_count("a"), 1);
        assert_eq!(b.next_token_text_count("b"), 0);
        assert!(b.consume_token_text("a,"));
        assert_eq!(b.token_type(), Some(IDENT));
    }

    #[test]
    fn recursion_guard_reports_error() {
        let mut b = builder("a");
        let root = b.mark();
        assert!(b.recursion_guard(MAX_RECURSION_LEVEL, "Item"));
        assert!(!b.recursion_guard(MAX_RECURSION_LEVEL + 1, "Item"));
        b.advance_lexer();
        root.done(&mut b, ROOT);
        let tree = SyntaxNode::new_detached(b.build_tree());
        let error = tree.children().next().unwrap();
        assert_eq!(
            error.error_message(),
            Some("Maximum recursion level (1000) reached in 'Item'")
        );
    }

    #[test]
    fn flags_stack() {
        let mut b = builder("a");
        b.set_flags(1);
        b.push_flags(3);
        assert_eq!(b.flags(), 3);
        b.pop_flags();
        assert_eq!(b.flags(), 1);
    }

    /// `File ::= Item*`, `Item ::= identifier ',' { pin = 1 recoverWhile = item_recover }`,
    /// `private item_recover ::= !identifier`, written the way Grammar-Kit generates it.
    mod generated {
        use super::*;

        pub fn parse(text: &str) -> GreenNode {
            let mut b = builder(text);
            let marker = b.enter_section(0, Modifiers::COLLAPSE, None, None);
            let result = file(&mut b, 1);
            b.exit_section(
                0,
                Some(marker),
                Some(ROOT),
                result,
                true,
                Some(&true_condition),
            );
            b.build_tree()
        }

        fn file(b: &mut PsiBuilder, level: i32) -> bool {
            if !b.recursion_guard(level, "File") {
                return false;
            }
            loop {
                let position = b.current_position();
                if !item(b, level + 1) {
                    break;
                }
                if !b.empty_element_parsed_guard("File", position) {
                    break;
                }
            }
            true
        }

        fn item(b: &mut PsiBuilder, level: i32) -> bool {
            if !b.recursion_guard(level, "Item") {
                return false;
            }
            let marker = b.enter_section(level, Modifiers::empty(), Some(ITEM), Some("<item>"));
            let mut result = b.consume_token(IDENT);
            let pinned = result;
            result = result && b.consume_token(COMMA);
            b.exit_section(
                level,
                Some(marker),
                None,
                result,
                pinned,
                Some(&item_recover),
            );
            result || pinned
        }

        fn item_recover(b: &mut PsiBuilder, level: i32) -> bool {
            if !b.recursion_guard(level, "item_recover") {
                return false;
            }
            let marker = b.enter_section(level, Modifiers::NOT, None, None);
            let result = !b.consume_token(IDENT);
            b.exit_section(level, Some(marker), None, result, false, None);
            result
        }
    }

    #[test]
    fn generated_parser_reports_pinned_errors() {
        let text = "a, b c, d,";
        let tree = generated::parse(text);
        assert_eq!(tree.text(), text);
        assert_eq!(
            dump(tree),
            r#"ROOT@0..10
  ITEM@0..2
    identifier@0..1 "a"
    ,@1..2 ","
  WHITE_SPACE@2..3 " "
  ITEM@3..4
    identifier@3..4 "b"
  ERROR@4..4 "',' expected, got 'c'"
  WHITE_SPACE@4..5 " "
  ITEM@5..7
    identifier@5..6 "c"
    ,@6..7 ","
  WHITE_SPACE@7..8 " "
  ITEM@8..10
    identifier@8..9 "d"
    ,@9..10 ","
"#
        );
    }

    #[test]
    fn generated_parser_root_eats_trailing_tokens() {
        let text = "} a,";
        let tree = generated::parse(text);
        assert_eq!(tree.text(), text);
        assert_eq!(
            dump(tree),
            r#"ROOT@0..4
  ERROR@0..1 "identifier expected, got '}'"
    }@0..1 "}"
  WHITE_SPACE@1..2 " "
  identifier@2..3 "a"
  ,@3..4 ","
"#
        );
    }

    #[test]
    fn generated_parser_extends_previous_element_over_recovered_tokens() {
        let text = "a, } { b } , c,";
        let tree = generated::parse(text);
        assert_eq!(tree.text(), text);
        assert_eq!(
            dump(tree),
            r#"ROOT@0..15
  ITEM@0..12
    identifier@0..1 "a"
    ,@1..2 ","
    WHITE_SPACE@2..3 " "
    ERROR@3..4 "'}' unexpected"
      }@3..4 "}"
    WHITE_SPACE@4..5 " "
    DUMMY@5..10
      {@5..6 "{"
      DUMMY@6..8
        WHITE_SPACE@6..7 " "
        identifier@7..8 "b"
      WHITE_SPACE@8..9 " "
      }@9..10 "}"
    WHITE_SPACE@10..11 " "
    ,@11..12 ","
  WHITE_SPACE@12..13 " "
  ITEM@13..15
    identifier@13..14 "c"
    ,@14..15 ","
"#
        );
    }
}
