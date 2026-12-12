//! Code completion, replacing IntelliJ's `CompletionContributor`, `CompletionProvider`,
//! `CompletionResultSet`, `LookupElement`, `InsertionContext` and the completion sorter.

use std::any::Any;
use std::cell::RefCell;
use std::cmp::Ordering;
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use rover_base::icons::RsIcon;
use rover_base::text::{TextRange, TextSize};
use rover_base::user_data::UserDataMap;
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;
use rover_db::edit::Document;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::pattern::{ProcessingContext, PsiPattern};
use rover_syntax::ptr::NodeKey;
use rover_syntax::red::{SyntaxElement, SyntaxNode, SyntaxToken};
use rover_syntax::text_edit::{TextEdit, TextEditError};
use rover_syntax::toml_syntax::TomlSyntaxKind;
use rustc_hash::FxHashMap;
use smol_str::SmolStr;

use crate::framework::action::find_element_at;
use crate::framework::editor::{Editor, RangeMarker, RangeMarkerId};
use crate::framework::prefix_matcher::CamelHumpMatcher;

/// Inserted at the caret of the file copy completion runs on, so that there is an identifier to
/// complete.
pub const DUMMY_IDENTIFIER: &str = "IntellijIdeaRulezzz ";
pub const DUMMY_IDENTIFIER_TRIMMED: &str = "IntellijIdeaRulezzz";

/// Completes the item and inserts a line break, IntelliJ's `Lookup.NORMAL_SELECT_CHAR`.
pub const NORMAL_SELECT_CHAR: char = '\n';
/// Completes the item replacing the identifier after the caret, `Lookup.REPLACE_SELECT_CHAR`.
pub const REPLACE_SELECT_CHAR: char = '\t';
/// Completes the item and the statement, `Lookup.COMPLETE_STATEMENT_SELECT_CHAR`.
pub const COMPLETE_STATEMENT_SELECT_CHAR: char = '\r';
/// Completes the only item automatically, `Lookup.AUTO_INSERT_SELECT_CHAR`.
pub const AUTO_INSERT_SELECT_CHAR: char = '\0';

/// Whether the character that completed an item is inserted after it.
pub fn should_add_completion_char(completion_char: char) -> bool {
    !matches!(
        completion_char,
        AUTO_INSERT_SELECT_CHAR
            | REPLACE_SELECT_CHAR
            | NORMAL_SELECT_CHAR
            | COMPLETE_STATEMENT_SELECT_CHAR
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CompletionType {
    Basic,
    Smart,
    ClassName,
}

/// The state completion is started in, adjustable by contributors before the file copy is
/// made, IntelliJ's `CompletionInitializationContext`.
#[derive(Debug, Clone)]
pub struct CompletionInitializationContext {
    pub file: SyntaxNode,
    pub completion_type: CompletionType,
    pub invocation_count: u32,
    pub start_offset: TextSize,
    pub selection_end_offset: TextSize,
    pub identifier_end_offset: TextSize,
    pub dummy_identifier: String,
}

impl CompletionInitializationContext {
    pub fn new(
        file: SyntaxNode,
        text: &str,
        caret: TextSize,
        completion_type: CompletionType,
        invocation_count: u32,
    ) -> CompletionInitializationContext {
        CompletionInitializationContext {
            file,
            completion_type,
            invocation_count,
            start_offset: caret,
            selection_end_offset: caret,
            identifier_end_offset: identifier_end(text, caret),
            dummy_identifier: DUMMY_IDENTIFIER.to_owned(),
        }
    }
}

/// The end of the identifier starting at `offset`.
pub fn identifier_end(text: &str, offset: TextSize) -> TextSize {
    let rest = &text[usize::from(offset)..];
    let len = rest
        .char_indices()
        .find(|&(_, c)| !is_identifier_part(c))
        .map_or(rest.len(), |(i, _)| i);
    offset + TextSize::try_from(len).expect("invariant: the text fits TextSize")
}

fn is_identifier_part(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

/// Whether `token` is in a TOML tree, whose raw kinds must not be read as Rust ones. Only TOML
/// trees are rooted at a token-sized kind: the roots of Rust trees are nodes.
fn is_toml_tree(token: &SyntaxToken) -> bool {
    token.parent().is_some_and(|parent| {
        parent
            .ancestors()
            .last()
            .is_some_and(|root| root.kind() == TomlSyntaxKind::TOML_FILE.raw())
    })
}

/// The prefix before `offset` in `position`, IntelliJ's `CompletionData.findPrefixStatic`.
///
/// Number literals and lifetimes have their whole text before the caret as the prefix. In
/// comments the prefix is the identifier prefix; otherwise it is the text of the leaf up to
/// `offset` without the leading characters that cannot be part of an identifier, as in
/// `CompletionData.findPrefixDefault`.
pub fn find_prefix(position: &SyntaxToken, offset: TextSize) -> String {
    let range = position.text_range();
    if !range.contains_inclusive(offset) {
        return String::new();
    }
    let text = position.text();
    let before = &text[..usize::from(offset - range.start())];
    let kind = position.kind();
    let is_comment = if is_toml_tree(position) {
        kind == TomlSyntaxKind::COMMENT.raw()
    } else {
        if kind == SyntaxKind::INTEGER_LITERAL.raw() || kind == SyntaxKind::FLOAT_LITERAL.raw() {
            return before.to_owned();
        }
        if kind == SyntaxKind::QUOTE_IDENTIFIER.raw()
            && position.parent().is_some_and(|parent| {
                matches!(
                    SyntaxKind::from_raw(parent.kind()),
                    Some(SyntaxKind::LIFETIME | SyntaxKind::LABEL)
                )
            })
        {
            return before.to_owned();
        }
        SyntaxKind::from_raw(kind).is_some_and(SyntaxKind::is_trivia)
    };
    if is_comment {
        let start = before
            .char_indices()
            .rev()
            .take_while(|&(_, c)| is_identifier_part(c))
            .last()
            .map_or(before.len(), |(i, _)| i);
        return before[start..].to_owned();
    }
    if before.chars().next_back().is_none_or(char::is_whitespace) {
        return String::new();
    }
    before
        .trim()
        .trim_start_matches(|c: char| !is_identifier_part(c))
        .trim()
        .to_owned()
}

/// The parameters of one completion invocation, IntelliJ's `CompletionParameters`.
#[derive(Debug, Clone)]
pub struct CompletionParameters {
    /// The leaf at the caret in the file copy with the dummy identifier inserted.
    pub position: SyntaxToken,
    /// The root of the file completion was invoked in.
    pub original_file: SyntaxNode,
    /// The caret offset, the same in the original file and in the copy.
    pub offset: TextSize,
    pub completion_type: CompletionType,
    /// How many times completion was invoked in a row; zero for auto-popup completion.
    pub invocation_count: u32,
    /// If set, out-of-scope items (which are imported on insertion) are only offered once a
    /// part of their name is typed, and only as many of the best matching ones. For clients
    /// that request completion again for every typed character and show a bounded list, where
    /// making items of every crate for a short prefix would only cost time.
    pub out_of_scope_items_limit: Option<usize>,
}

impl CompletionParameters {
    pub fn is_auto_popup(&self) -> bool {
        self.invocation_count == 0
    }

    pub fn position_element(&self) -> SyntaxElement {
        self.position.clone().into()
    }
}

/// Modifies the document after an item is inserted, IntelliJ's `InsertHandler`.
pub trait InsertHandler: Any + Send + Sync {
    fn handle_insert(&self, context: &mut InsertionContext<'_>, item: &LookupElement);
}

impl<F> InsertHandler for F
where
    F: Fn(&mut InsertionContext<'_>, &LookupElement) + Send + Sync + 'static,
{
    fn handle_insert(&self, context: &mut InsertionContext<'_>, item: &LookupElement) {
        self(context, item)
    }
}

/// An item of the completion list, IntelliJ's `LookupElementBuilder` decorated with a priority.
pub struct LookupElement {
    lookup_string: SmolStr,
    additional_lookup_strings: Vec<SmolStr>,
    presentable_text: Option<String>,
    tail_text: Option<String>,
    tail_text_grayed: bool,
    type_text: Option<String>,
    icon: Option<RsIcon>,
    bold: bool,
    strikeout: bool,
    priority: f64,
    case_sensitive: bool,
    insert_handler: Option<Arc<dyn InsertHandler>>,
    psi_element: Option<NodeKey>,
    user_data: UserDataMap,
}

impl LookupElement {
    pub fn create(lookup_string: impl Into<SmolStr>) -> LookupElement {
        LookupElement {
            lookup_string: lookup_string.into(),
            additional_lookup_strings: Vec::new(),
            presentable_text: None,
            tail_text: None,
            tail_text_grayed: false,
            type_text: None,
            icon: None,
            bold: false,
            strikeout: false,
            priority: 0.0,
            case_sensitive: true,
            insert_handler: None,
            psi_element: None,
            user_data: UserDataMap::new(),
        }
    }

    pub fn with_presentable_text(mut self, text: impl Into<String>) -> LookupElement {
        self.presentable_text = Some(text.into());
        self
    }

    pub fn with_tail_text(mut self, text: impl Into<String>, grayed: bool) -> LookupElement {
        self.tail_text = Some(text.into());
        self.tail_text_grayed = grayed;
        self
    }

    pub fn with_type_text(mut self, text: impl Into<String>) -> LookupElement {
        self.type_text = Some(text.into());
        self
    }

    pub fn with_icon(mut self, icon: impl Into<RsIcon>) -> LookupElement {
        self.icon = Some(icon.into());
        self
    }

    pub fn bold(mut self) -> LookupElement {
        self.bold = true;
        self
    }

    pub fn strikeout(mut self) -> LookupElement {
        self.strikeout = true;
        self
    }

    /// Another string the item can be found by.
    pub fn with_lookup_string(mut self, lookup_string: impl Into<SmolStr>) -> LookupElement {
        self.additional_lookup_strings.push(lookup_string.into());
        self
    }

    pub fn with_case_sensitivity(mut self, case_sensitive: bool) -> LookupElement {
        self.case_sensitive = case_sensitive;
        self
    }

    pub fn with_insert_handler(mut self, handler: impl InsertHandler + 'static) -> LookupElement {
        self.insert_handler = Some(Arc::new(handler));
        self
    }

    pub fn with_shared_insert_handler(mut self, handler: Arc<dyn InsertHandler>) -> LookupElement {
        self.insert_handler = Some(handler);
        self
    }

    pub fn with_psi_element(mut self, element: NodeKey) -> LookupElement {
        self.psi_element = Some(element);
        self
    }

    /// IntelliJ's `PrioritizedLookupElement.withPriority`: higher priorities come first.
    pub fn with_priority(mut self, priority: f64) -> LookupElement {
        self.priority = priority;
        self
    }

    pub fn lookup_string(&self) -> &str {
        &self.lookup_string
    }

    pub fn all_lookup_strings(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.lookup_string.as_str())
            .chain(self.additional_lookup_strings.iter().map(SmolStr::as_str))
    }

    /// The text shown in the list, the lookup string unless set explicitly.
    pub fn presentable_text(&self) -> &str {
        self.presentable_text
            .as_deref()
            .unwrap_or(&self.lookup_string)
    }

    pub fn tail_text(&self) -> Option<&str> {
        self.tail_text.as_deref()
    }

    pub fn is_tail_text_grayed(&self) -> bool {
        self.tail_text_grayed
    }

    pub fn type_text(&self) -> Option<&str> {
        self.type_text.as_deref()
    }

    pub fn icon(&self) -> Option<RsIcon> {
        self.icon
    }

    pub fn is_bold(&self) -> bool {
        self.bold
    }

    pub fn is_strikeout(&self) -> bool {
        self.strikeout
    }

    pub fn priority(&self) -> f64 {
        self.priority
    }

    pub fn is_case_sensitive(&self) -> bool {
        self.case_sensitive
    }

    pub fn insert_handler(&self) -> Option<&Arc<dyn InsertHandler>> {
        self.insert_handler.as_ref()
    }

    pub fn psi_element(&self) -> Option<NodeKey> {
        self.psi_element
    }

    /// Additional properties of the item, e.g. the ones IntelliJ-Rust's weighers sort by.
    pub fn user_data(&self) -> &UserDataMap {
        &self.user_data
    }

    /// Whether the lookup shows `self` and `other` as one item: IntelliJ keeps the arranged
    /// items in a set, where a `LookupElementBuilder` equals another one with the same lookup
    /// string, object and insert handler class. Items presented differently are kept apart.
    fn is_same_item(&self, other: &LookupElement) -> bool {
        let handler_type = |element: &LookupElement| {
            element
                .insert_handler
                .as_deref()
                .map(|handler| (handler as &dyn Any).type_id())
        };
        self.lookup_string == other.lookup_string
            && self.additional_lookup_strings == other.additional_lookup_strings
            && self.psi_element == other.psi_element
            && handler_type(self) == handler_type(other)
            && self.presentable_text == other.presentable_text
            && self.tail_text == other.tail_text
            && self.type_text == other.type_text
            && self.bold == other.bold
            && self.strikeout == other.strikeout
            && self.priority == other.priority
    }
}

impl fmt::Debug for LookupElement {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LookupElement")
            .field("lookup_string", &self.lookup_string)
            .field("presentable_text", &self.presentable_text)
            .field("tail_text", &self.tail_text)
            .field("type_text", &self.type_text)
            .field("priority", &self.priority)
            .finish_non_exhaustive()
    }
}

/// A named offset tracked while an item is inserted, IntelliJ's `OffsetKey`. Offsets movable to
/// the right move after text inserted at them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct OffsetKey {
    id: u32,
    movable_to_right: bool,
}

impl OffsetKey {
    pub const START_OFFSET: OffsetKey = OffsetKey {
        id: 0,
        movable_to_right: false,
    };
    pub const SELECTION_END_OFFSET: OffsetKey = OffsetKey {
        id: 1,
        movable_to_right: true,
    };
    pub const IDENTIFIER_END_OFFSET: OffsetKey = OffsetKey {
        id: 2,
        movable_to_right: true,
    };
    pub const TAIL_OFFSET: OffsetKey = OffsetKey {
        id: 3,
        movable_to_right: true,
    };
    const FIRST_TRACKED_ID: u32 = 4;
}

/// The state of the insertion of a completion item, IntelliJ's `InsertionContext`.
pub struct InsertionContext<'a> {
    pub db: &'a RoverDb,
    pub editor: &'a mut Editor,
    offsets: Vec<(OffsetKey, RangeMarkerId)>,
    next_key_id: u32,
    completion_char: char,
    add_completion_char: bool,
}

impl<'a> InsertionContext<'a> {
    pub fn new(
        db: &'a RoverDb,
        editor: &'a mut Editor,
        start_offset: TextSize,
        selection_end_offset: TextSize,
        identifier_end_offset: TextSize,
        completion_char: char,
    ) -> InsertionContext<'a> {
        let tail_offset = editor.caret_offset();
        let mut context = InsertionContext {
            db,
            editor,
            offsets: Vec::new(),
            next_key_id: OffsetKey::FIRST_TRACKED_ID,
            completion_char,
            add_completion_char: should_add_completion_char(completion_char),
        };
        context.add_offset(OffsetKey::START_OFFSET, start_offset);
        context.add_offset(OffsetKey::SELECTION_END_OFFSET, selection_end_offset);
        context.add_offset(OffsetKey::IDENTIFIER_END_OFFSET, identifier_end_offset);
        context.add_offset(OffsetKey::TAIL_OFFSET, tail_offset);
        context
    }

    pub fn document(&self) -> &Document {
        self.editor.document()
    }

    pub fn completion_char(&self) -> char {
        self.completion_char
    }

    pub fn should_add_completion_char(&self) -> bool {
        self.add_completion_char
    }

    pub fn set_add_completion_char(&mut self, add: bool) {
        self.add_completion_char = add;
    }

    /// Registers `offset` under `key`; it moves with the modifications of the document.
    pub fn add_offset(&mut self, key: OffsetKey, offset: TextSize) {
        self.remove_offset(key);
        let marker = self.editor.add_range_marker(
            RangeMarker::new(TextRange::empty(offset)).greedy(false, key.movable_to_right),
        );
        self.offsets.push((key, marker));
    }

    pub fn remove_offset(&mut self, key: OffsetKey) {
        if let Some(index) = self.offsets.iter().position(|(it, _)| *it == key) {
            let (_, marker) = self.offsets.remove(index);
            self.editor.dispose_range_marker(marker);
        }
    }

    /// The current value of an offset; `None` if it is not registered or the text around it was
    /// removed.
    pub fn offset(&self, key: OffsetKey) -> Option<TextSize> {
        let (_, marker) = self.offsets.iter().find(|(it, _)| *it == key)?;
        self.editor.marker_range(*marker).map(|range| range.end())
    }

    /// Tracks another offset, IntelliJ's `InsertionContext.trackOffset`.
    pub fn track_offset(&mut self, offset: TextSize, movable_to_right: bool) -> OffsetKey {
        let key = OffsetKey {
            id: self.next_key_id,
            movable_to_right,
        };
        self.next_key_id += 1;
        self.add_offset(key, offset);
        key
    }

    pub fn start_offset(&self) -> TextSize {
        self.offset(OffsetKey::START_OFFSET).unwrap_or_default()
    }

    pub fn selection_end_offset(&self) -> TextSize {
        self.offset(OffsetKey::SELECTION_END_OFFSET)
            .unwrap_or_else(|| self.start_offset())
    }

    pub fn identifier_end_offset(&self) -> TextSize {
        self.offset(OffsetKey::IDENTIFIER_END_OFFSET)
            .unwrap_or_else(|| self.selection_end_offset())
    }

    pub fn tail_offset(&self) -> TextSize {
        self.offset(OffsetKey::TAIL_OFFSET)
            .unwrap_or_else(|| self.selection_end_offset())
    }

    pub fn set_tail_offset(&mut self, offset: TextSize) {
        self.add_offset(OffsetKey::TAIL_OFFSET, offset);
    }

    /// Applies the modifications of the document to the database, IntelliJ's
    /// `InsertionContext.commitDocument`.
    pub fn commit_document(&mut self) -> Result<(), rover_db::ChangeError> {
        self.editor.commit(self.db).map(drop)
    }
}

impl Drop for InsertionContext<'_> {
    fn drop(&mut self) {
        for (_, marker) in self.offsets.drain(..) {
            self.editor.dispose_range_marker(marker);
        }
    }
}

/// Inserts `item` into the editor replacing the prefix that starts at `prefix_start`: the text
/// up to the caret, or the whole identifier at the caret when completed with
/// [`REPLACE_SELECT_CHAR`]. Then runs the insert handler of the item and adds the completion
/// character.
pub fn insert_lookup_element(
    db: &RoverDb,
    editor: &mut Editor,
    item: &LookupElement,
    prefix_start: TextSize,
    completion_char: char,
) -> Result<(), TextEditError> {
    let caret = editor.caret_offset();
    let selection_end = editor
        .selection_range()
        .map_or(caret, |selection| selection.end().max(caret));
    let identifier_end = identifier_end(editor.text(), selection_end);
    let replace_end = if completion_char == REPLACE_SELECT_CHAR {
        identifier_end
    } else {
        selection_end
    };
    editor.remove_selection();
    let lookup_string = item.lookup_string();
    editor.replace_string(TextRange::new(prefix_start, replace_end), lookup_string)?;
    let inserted_end = prefix_start + TextSize::of(lookup_string);
    editor.move_caret_to_offset(inserted_end);
    let identifier_end = if completion_char == REPLACE_SELECT_CHAR {
        inserted_end
    } else {
        inserted_end + (identifier_end - replace_end)
    };
    let mut context = InsertionContext::new(
        db,
        editor,
        prefix_start,
        inserted_end,
        identifier_end,
        completion_char,
    );
    if let Some(handler) = item.insert_handler().cloned() {
        handler.handle_insert(&mut context, item);
    }
    if context.should_add_completion_char() {
        let tail = context.tail_offset();
        let mut buf = [0; 4];
        let text = completion_char.encode_utf8(&mut buf);
        context.editor.insert_string(tail, text)?;
        context
            .editor
            .move_caret_to_offset(tail + TextSize::of(&*text));
    }
    Ok(())
}

/// Weighs completion items for sorting, lower weights first, IntelliJ's `LookupElementWeigher`.
pub trait LookupElementWeigher: Send + Sync {
    fn id(&self) -> &str;

    fn weigh(&self, element: &LookupElement, matcher: &CamelHumpMatcher) -> f64;
}

/// Exact start matches before middle matches, IntelliJ's `PreferStartMatching`.
struct PreferStartMatching;

impl LookupElementWeigher for PreferStartMatching {
    fn id(&self) -> &str {
        "middleMatching"
    }

    fn weigh(&self, element: &LookupElement, matcher: &CamelHumpMatcher) -> f64 {
        f64::from(u8::from(
            !matcher.is_start_match_any(element.all_lookup_strings()),
        ))
    }
}

/// Higher priorities first, IntelliJ's `PriorityWeigher`.
struct PriorityWeigher;

impl LookupElementWeigher for PriorityWeigher {
    fn id(&self) -> &str {
        "priority"
    }

    fn weigh(&self, element: &LookupElement, _matcher: &CamelHumpMatcher) -> f64 {
        -element.priority()
    }
}

/// Better prefix matches first, IntelliJ's `RealPrefixMatchingWeigher`.
struct RealPrefixMatchingWeigher;

impl LookupElementWeigher for RealPrefixMatchingWeigher {
    fn id(&self) -> &str {
        "prefix"
    }

    fn weigh(&self, element: &LookupElement, matcher: &CamelHumpMatcher) -> f64 {
        let best = element
            .all_lookup_strings()
            .map(|name| matcher.matching_degree(name))
            .max()
            .unwrap_or(i32::MIN);
        if best == i32::MIN {
            f64::from(i32::MAX)
        } else {
            -f64::from(best)
        }
    }
}

/// An ordered list of weighers, IntelliJ's `CompletionSorter`. Items are compared by the
/// weighers in order; ties are ordered by lookup string, then by insertion order.
#[derive(Clone, Default)]
pub struct CompletionSorter {
    weighers: Vec<Arc<dyn LookupElementWeigher>>,
}

impl CompletionSorter {
    pub fn empty() -> CompletionSorter {
        CompletionSorter::default()
    }

    /// The platform sorter: start matches, then priority, then prefix matching degree.
    pub fn default_sorter() -> CompletionSorter {
        CompletionSorter::empty()
            .weigh(Arc::new(PreferStartMatching))
            .weigh(Arc::new(PriorityWeigher))
            .weigh(Arc::new(RealPrefixMatchingWeigher))
    }

    pub fn weigh(mut self, weigher: Arc<dyn LookupElementWeigher>) -> CompletionSorter {
        self.weighers.push(weigher);
        self
    }

    /// Inserts `weighers` before the weigher with id `anchor`, or appends them if there is none.
    pub fn weigh_before(
        mut self,
        anchor: &str,
        weighers: Vec<Arc<dyn LookupElementWeigher>>,
    ) -> CompletionSorter {
        let index = self
            .weighers
            .iter()
            .position(|it| it.id() == anchor)
            .unwrap_or(self.weighers.len());
        self.weighers.splice(index..index, weighers);
        self
    }

    /// Inserts `weighers` after the weigher with id `anchor`, or appends them if there is none.
    pub fn weigh_after(
        mut self,
        anchor: &str,
        weighers: Vec<Arc<dyn LookupElementWeigher>>,
    ) -> CompletionSorter {
        let index = self
            .weighers
            .iter()
            .position(|it| it.id() == anchor)
            .map_or(self.weighers.len(), |index| index + 1);
        self.weighers.splice(index..index, weighers);
        self
    }

    pub fn without(mut self, id: &str) -> CompletionSorter {
        self.weighers.retain(|it| it.id() != id);
        self
    }

    pub fn weigher_ids(&self) -> impl Iterator<Item = &str> {
        self.weighers.iter().map(|it| it.id())
    }

    fn weights(&self, element: &LookupElement, matcher: &CamelHumpMatcher) -> Vec<f64> {
        self.weighers
            .iter()
            .map(|weigher| weigher.weigh(element, matcher))
            .collect()
    }
}

impl fmt::Debug for CompletionSorter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.weigher_ids()).finish()
    }
}

/// An item added to a [`CompletionResultSet`] with the matcher and sorter it was added with.
pub struct CompletionResult {
    pub element: LookupElement,
    pub matcher: Arc<CamelHumpMatcher>,
    pub sorter: CompletionSorter,
}

impl fmt::Debug for CompletionResult {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CompletionResult")
            .field("element", &self.element)
            .field("prefix", &self.matcher.prefix())
            .finish()
    }
}

#[derive(Default)]
struct CompletionSink {
    results: Vec<CompletionResult>,
    stopped: bool,
}

/// Collects the items of a completion invocation, IntelliJ's `CompletionResultSet`. Result sets
/// derived with another prefix matcher or sorter share the collected items.
pub struct CompletionResultSet {
    sink: Rc<RefCell<CompletionSink>>,
    matcher: Arc<CamelHumpMatcher>,
    sorter: CompletionSorter,
}

impl CompletionResultSet {
    pub fn new(prefix: &str) -> CompletionResultSet {
        CompletionResultSet {
            sink: Rc::default(),
            matcher: Arc::new(CamelHumpMatcher::new(prefix, true)),
            sorter: CompletionSorter::default_sorter(),
        }
    }

    pub fn prefix_matcher(&self) -> &CamelHumpMatcher {
        &self.matcher
    }

    pub fn sorter(&self) -> &CompletionSorter {
        &self.sorter
    }

    pub fn with_prefix_matcher(&self, prefix: &str) -> CompletionResultSet {
        self.with_matcher(self.matcher.clone_with_prefix(prefix))
    }

    pub fn with_matcher(&self, matcher: CamelHumpMatcher) -> CompletionResultSet {
        CompletionResultSet {
            sink: self.sink.clone(),
            matcher: Arc::new(matcher),
            sorter: self.sorter.clone(),
        }
    }

    pub fn case_insensitive(&self) -> CompletionResultSet {
        self.with_matcher(CamelHumpMatcher::new(self.matcher.prefix(), false))
    }

    pub fn with_relevance_sorter(&self, sorter: CompletionSorter) -> CompletionResultSet {
        CompletionResultSet {
            sink: self.sink.clone(),
            matcher: self.matcher.clone(),
            sorter,
        }
    }

    /// Adds `element` if it matches the prefix.
    pub fn add_element(&mut self, element: LookupElement) {
        if !self
            .matcher
            .prefix_matches_any(element.all_lookup_strings(), element.is_case_sensitive())
        {
            return;
        }
        self.sink.borrow_mut().results.push(CompletionResult {
            element,
            matcher: self.matcher.clone(),
            sorter: self.sorter.clone(),
        });
    }

    /// Adds `element` without matching it against the prefix, for providers matching their items
    /// with a matcher of their own, like a custom IntelliJ `PrefixMatcher`. The prefix of this
    /// set is still the text the item replaces.
    pub fn add_matched_element(&mut self, element: LookupElement) {
        self.sink.borrow_mut().results.push(CompletionResult {
            element,
            matcher: self.matcher.clone(),
            sorter: self.sorter.clone(),
        });
    }

    /// Adds an item collected by another result set, with the matcher and sorter it was added
    /// with.
    pub fn add_result(&mut self, result: CompletionResult) {
        self.sink.borrow_mut().results.push(result);
    }

    pub fn add_all_elements(&mut self, elements: impl IntoIterator<Item = LookupElement>) {
        for element in elements {
            self.add_element(element);
        }
    }

    /// Stops the contributors and providers that would run after the current one.
    pub fn stop_here(&mut self) {
        self.sink.borrow_mut().stopped = true;
    }

    pub fn is_stopped(&self) -> bool {
        self.sink.borrow().stopped
    }

    pub fn len(&self) -> usize {
        self.sink.borrow().results.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The collected items, sorted. Items of all result sets sharing this one's items are
    /// returned; the sets must not be used afterwards.
    pub fn finish(self) -> Vec<CompletionResult> {
        let results = std::mem::take(&mut self.sink.borrow_mut().results);
        let mut weighted: Vec<(Vec<f64>, String, CompletionResult)> = results
            .into_iter()
            .map(|result| {
                let weights = result.sorter.weights(&result.element, &result.matcher);
                let name = result.element.lookup_string().to_lowercase();
                (weights, name, result)
            })
            .collect();
        weighted.sort_by(|(a, a_name, _), (b, b_name, _)| {
            compare_weights(a, b).then_with(|| a_name.cmp(b_name))
        });
        let mut items: Vec<CompletionResult> = Vec::with_capacity(weighted.len());
        let mut by_lookup_string: FxHashMap<SmolStr, Vec<usize>> = FxHashMap::default();
        for (_, _, result) in weighted {
            let same = by_lookup_string
                .entry(result.element.lookup_string.clone())
                .or_default();
            if !same
                .iter()
                .any(|&i| items[i].element.is_same_item(&result.element))
            {
                same.push(items.len());
                items.push(result);
            }
        }
        items
    }
}

fn compare_weights(a: &[f64], b: &[f64]) -> Ordering {
    a.iter()
        .zip(b)
        .map(|(a, b)| a.total_cmp(b))
        .find(|ordering| ordering.is_ne())
        .unwrap_or_else(|| a.len().cmp(&b.len()))
}

/// Adds completion items for positions matched by its pattern, IntelliJ's
/// `CompletionProvider`.
pub trait CompletionProvider: Send + Sync {
    fn add_completion_variants(
        &self,
        db: &RoverDb,
        parameters: &CompletionParameters,
        context: &ProcessingContext,
        result: &mut CompletionResultSet,
    );
}

/// IntelliJ's `CompletionContributor`.
pub trait CompletionContributor: Send + Sync {
    /// Adjusts the state completion starts in, e.g. the dummy identifier.
    fn before_completion(&self, _context: &mut CompletionInitializationContext) {}

    fn fill_completion_variants(
        &self,
        db: &RoverDb,
        parameters: &CompletionParameters,
        result: &mut CompletionResultSet,
    );
}

struct ProviderEntry {
    completion_type: Option<CompletionType>,
    pattern: PsiPattern,
    provider: Arc<dyn CompletionProvider>,
}

/// The providers registered by a contributor with `extend`, the default implementation of
/// IntelliJ's `CompletionContributor.fillCompletionVariants`.
#[derive(Default)]
pub struct CompletionProviders {
    entries: Vec<ProviderEntry>,
}

impl CompletionProviders {
    pub fn new() -> CompletionProviders {
        CompletionProviders::default()
    }

    /// Registers `provider` for positions matching `pattern` in completions of
    /// `completion_type` (any type if `None`).
    pub fn extend(
        &mut self,
        completion_type: Option<CompletionType>,
        pattern: PsiPattern,
        provider: Arc<dyn CompletionProvider>,
    ) {
        self.entries.push(ProviderEntry {
            completion_type,
            pattern,
            provider,
        });
    }

    /// Runs the providers whose patterns match the position, in registration order, until one
    /// of them stops the result set.
    pub fn fill_completion_variants(
        &self,
        db: &RoverDb,
        parameters: &CompletionParameters,
        result: &mut CompletionResultSet,
    ) {
        let position = parameters.position_element();
        for entry in &self.entries {
            if entry
                .completion_type
                .is_some_and(|it| it != parameters.completion_type)
            {
                continue;
            }
            let context = ProcessingContext::new();
            if !entry.pattern.accepts_in(&position, &context) {
                continue;
            }
            entry
                .provider
                .add_completion_variants(db, parameters, &context, result);
            if result.is_stopped() {
                return;
            }
        }
    }
}

/// The items of a basic completion at the caret of an editor and where their prefix starts.
pub struct BasicCompletion {
    pub results: Vec<CompletionResult>,
    pub prefix_start: TextSize,
}

/// Runs basic completion at the caret of `editor` (a Rust file with a committed document) the
/// way `CodeCompletionHandlerBase` does: `contributors` run on a copy of the file with the dummy
/// identifier inserted at the caret, in place of the selection.
pub fn complete_basic(
    db: &RoverDb,
    editor: &Editor,
    contributors: &[Arc<dyn CompletionContributor>],
    invocation_count: u32,
) -> Option<BasicCompletion> {
    let file = RsFile::from_file_id(db, editor.file_id())?;
    let original = db.rust_syntax(editor.file_id())?;
    let text = editor.text();
    let caret = editor.caret_offset();
    let mut context = CompletionInitializationContext::new(
        original.clone(),
        text,
        caret,
        CompletionType::Basic,
        invocation_count,
    );
    if let Some(selection) = editor.selection_range() {
        context.start_offset = selection.start();
        context.selection_end_offset = selection.end();
    }
    for contributor in contributors {
        contributor.before_completion(&mut context);
    }
    let edit = TextEdit::replace(
        TextRange::new(context.start_offset, context.selection_end_offset),
        context.dummy_identifier.clone(),
    );
    let copy = file.copy_with_edit(db, edit)?.psi_node().syntax(db);
    let offset = context.start_offset;
    let position = find_element_at(&copy, offset)?;
    let prefix = find_prefix(&position, offset);
    let parameters = CompletionParameters {
        position,
        original_file: original,
        offset,
        completion_type: CompletionType::Basic,
        invocation_count,
        out_of_scope_items_limit: None,
    };
    let contributors: Vec<&dyn CompletionContributor> =
        contributors.iter().map(|it| &**it).collect();
    let results = collect_completions(db, &contributors, &parameters, &prefix);
    Some(BasicCompletion {
        results,
        prefix_start: offset - TextSize::of(prefix.as_str()),
    })
}

/// Runs `contributors` in order until one of them stops, collecting their items for `prefix`.
pub fn collect_completions(
    db: &RoverDb,
    contributors: &[&dyn CompletionContributor],
    parameters: &CompletionParameters,
    prefix: &str,
) -> Vec<CompletionResult> {
    let mut result = CompletionResultSet::new(prefix);
    for contributor in contributors {
        contributor.fill_completion_variants(db, parameters, &mut result);
        if result.is_stopped() {
            break;
        }
    }
    result.finish()
}
