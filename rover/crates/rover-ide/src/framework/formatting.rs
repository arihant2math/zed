//! A headless implementation of IntelliJ's formatting model: a language describes the code as
//! a tree of [`Block`]s with indents, alignments, wraps and spacings between neighbours, and
//! the engine rewrites the whitespace between the leaf blocks accordingly.

use std::fmt;
use std::ops::Add;
use std::sync::Arc;

use rover_base::text::{TextRange, TextSize};
use rover_syntax::green::RawSyntaxKind;
use rover_syntax::red::SyntaxElement;
use rover_syntax::text_edit::{Indel, TextEdit};
use rover_syntax::token_set::TokenSet;
use rustc_hash::FxHashMap;

/// How many characters a dependency range may span before it counts as multi-line.
const MAX_RIGHT_MARGIN: u32 = 1000;

/// How often formatting restarts because of wraps and dependent spacings at most.
const MAX_ITERATIONS: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndentOptions {
    pub indent_size: u32,
    pub continuation_indent_size: u32,
    pub tab_size: u32,
    pub use_tab_character: bool,
    pub label_indent_size: i32,
}

/// The defaults of Rust files: `RsLanguageCodeStyleSettingsProvider.customizeDefaults` makes the
/// continuation indent as wide as the normal one.
impl Default for IndentOptions {
    fn default() -> IndentOptions {
        IndentOptions {
            indent_size: 4,
            continuation_indent_size: 4,
            tab_size: 4,
            use_tab_character: false,
            label_indent_size: 0,
        }
    }
}

/// The language-independent code style settings, IntelliJ's `CommonCodeStyleSettings`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommonCodeStyleSettings {
    pub indent_options: IndentOptions,
    pub right_margin: u32,
    pub keep_line_breaks: bool,
    pub keep_blank_lines_in_code: i32,
    pub keep_blank_lines_in_declarations: i32,
    pub align_multiline_parameters: bool,
    pub align_multiline_parameters_in_calls: bool,
    pub align_multiline_chained_methods: bool,
}

/// The defaults of Rust files, as customized by `RsLanguageCodeStyleSettingsProvider`.
impl Default for CommonCodeStyleSettings {
    fn default() -> CommonCodeStyleSettings {
        CommonCodeStyleSettings {
            indent_options: IndentOptions::default(),
            right_margin: 100,
            keep_line_breaks: true,
            keep_blank_lines_in_code: 2,
            keep_blank_lines_in_declarations: 2,
            align_multiline_parameters: true,
            align_multiline_parameters_in_calls: true,
            align_multiline_chained_methods: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IndentKind {
    None,
    Normal,
    Continuation,
    /// A continuation indent, except for the first child of a block.
    ContinuationWithoutFirst,
    Label,
    Spaces(i32),
    OutdentNormal,
    OutdentSpaces(i32),
}

/// The indent of a block relative to its parent, applied when the block starts a line,
/// IntelliJ's `Indent`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Indent {
    pub kind: IndentKind,
    /// Relative to the line the block starts on rather than to the parent block.
    pub absolute: bool,
    /// Relative to the start column of the direct parent, even when the parent does not start
    /// a line.
    pub relative_to_direct_parent: bool,
    /// Applied to the children of the block even when the block does not start a line.
    pub enforce_indent_to_children: bool,
    pub enforce_children_relative_to_me: bool,
}

impl Indent {
    const fn of(kind: IndentKind) -> Indent {
        Indent {
            kind,
            absolute: false,
            relative_to_direct_parent: false,
            enforce_indent_to_children: false,
            enforce_children_relative_to_me: false,
        }
    }

    pub const fn none() -> Indent {
        Indent::of(IndentKind::None)
    }

    pub const fn normal() -> Indent {
        Indent::of(IndentKind::Normal)
    }

    pub const fn continuation() -> Indent {
        Indent::of(IndentKind::Continuation)
    }

    pub const fn continuation_without_first() -> Indent {
        Indent::of(IndentKind::ContinuationWithoutFirst)
    }

    pub const fn label() -> Indent {
        Indent::of(IndentKind::Label)
    }

    pub const fn spaces(count: i32) -> Indent {
        Indent::of(IndentKind::Spaces(count))
    }

    pub const fn absolute_none() -> Indent {
        Indent {
            absolute: true,
            ..Indent::none()
        }
    }

    pub const fn absolute_label() -> Indent {
        Indent {
            absolute: true,
            ..Indent::label()
        }
    }

    pub const fn with_relative_to_direct_parent(mut self, value: bool) -> Indent {
        self.relative_to_direct_parent = value;
        self
    }

    pub const fn with_enforce_indent_to_children(mut self, value: bool) -> Indent {
        self.enforce_indent_to_children = value;
        self
    }

    fn is_relative(&self) -> bool {
        matches!(
            self.kind,
            IndentKind::Normal | IndentKind::Continuation | IndentKind::ContinuationWithoutFirst
        )
    }
}

/// An indent as indentation (possibly tabs) plus alignment spaces, IntelliJ's `IndentData`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct IndentData {
    pub indent_spaces: i32,
    pub spaces: i32,
}

impl Add for IndentData {
    type Output = IndentData;

    fn add(self, other: IndentData) -> IndentData {
        IndentData::new(
            self.indent_spaces + other.indent_spaces,
            self.spaces + other.spaces,
        )
    }
}

impl IndentData {
    pub const fn new(indent_spaces: i32, spaces: i32) -> IndentData {
        IndentData {
            indent_spaces,
            spaces,
        }
    }

    pub fn is_empty(self) -> bool {
        self.indent_spaces == 0 && self.spaces == 0
    }

    pub fn total(self) -> i32 {
        self.indent_spaces + self.spaces
    }
}

struct AlignmentData {
    allow_backward_shift: bool,
}

/// Blocks sharing an alignment start at the same column, IntelliJ's `Alignment`.
#[derive(Clone)]
pub struct Alignment(Arc<AlignmentData>);

impl Alignment {
    pub fn create() -> Alignment {
        Alignment::create_with_backward_shift(false)
    }

    /// An alignment that may move the first aligned block to the right when a later one cannot
    /// be moved left.
    pub fn create_with_backward_shift(allow_backward_shift: bool) -> Alignment {
        Alignment(Arc::new(AlignmentData {
            allow_backward_shift,
        }))
    }

    fn key(&self) -> usize {
        Arc::as_ptr(&self.0) as usize
    }
}

impl PartialEq for Alignment {
    fn eq(&self, other: &Alignment) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for Alignment {}

impl fmt::Debug for Alignment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Alignment({:#x})", self.key())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WrapType {
    None,
    /// Wraps a block when it does not fit the right margin.
    Normal,
    Always,
    /// Wraps all blocks sharing the wrap when one of them does not fit the right margin.
    ChopDownIfLong,
}

struct WrapData {
    kind: WrapType,
    wrap_first_element: bool,
}

/// Where line breaks may be inserted before blocks, IntelliJ's `Wrap`.
#[derive(Clone)]
pub struct Wrap(Arc<WrapData>);

impl Wrap {
    pub fn create(kind: WrapType, wrap_first_element: bool) -> Wrap {
        Wrap(Arc::new(WrapData {
            kind,
            wrap_first_element,
        }))
    }

    pub fn kind(&self) -> WrapType {
        self.0.kind
    }

    fn key(&self) -> usize {
        Arc::as_ptr(&self.0) as usize
    }
}

impl PartialEq for Wrap {
    fn eq(&self, other: &Wrap) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for Wrap {}

impl fmt::Debug for Wrap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Wrap({:?}, {:#x})", self.0.kind, self.key())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DependentSpacingTrigger {
    HasLineFeeds,
    DoesNotHaveLineFeeds,
}

/// When and how a dependent spacing changes, IntelliJ's `DependentSpacingRule`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DependentSpacingRule {
    pub trigger: DependentSpacingTrigger,
    pub min_line_feeds: Option<i32>,
    pub max_line_feeds: Option<i32>,
}

impl DependentSpacingRule {
    /// A line break when the dependency spans several lines.
    pub const DEFAULT: DependentSpacingRule = DependentSpacingRule {
        trigger: DependentSpacingTrigger::HasLineFeeds,
        min_line_feeds: Some(1),
        max_line_feeds: None,
    };
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct SpacingDependency {
    ranges: Vec<TextRange>,
    rule: DependentSpacingRule,
}

/// The allowed whitespace between two neighbouring blocks, IntelliJ's `Spacing`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Spacing {
    min_spaces: i32,
    max_spaces: i32,
    min_line_feeds: i32,
    pref_line_feeds: i32,
    keep_blank_lines: i32,
    read_only: bool,
    safe: bool,
    keep_line_breaks: bool,
    keep_first_column: bool,
    dependency: Option<Arc<SpacingDependency>>,
}

impl Spacing {
    #[allow(clippy::too_many_arguments)]
    fn new(
        min_spaces: i32,
        max_spaces: i32,
        min_line_feeds: i32,
        read_only: bool,
        safe: bool,
        keep_line_breaks: bool,
        keep_blank_lines: i32,
        keep_first_column: bool,
        pref_line_feeds: i32,
    ) -> Spacing {
        let keep_blank_lines = if min_line_feeds > 1 && min_line_feeds - 1 > keep_blank_lines {
            min_line_feeds - 1
        } else {
            keep_blank_lines
        };
        Spacing {
            min_spaces,
            max_spaces: max_spaces.max(min_spaces),
            min_line_feeds,
            pref_line_feeds,
            keep_blank_lines,
            read_only,
            safe,
            keep_line_breaks,
            keep_first_column,
            dependency: None,
        }
    }

    pub fn create_spacing(
        min_spaces: i32,
        max_spaces: i32,
        min_line_feeds: i32,
        keep_line_breaks: bool,
        keep_blank_lines: i32,
    ) -> Spacing {
        Spacing::create_spacing_with_pref_line_feeds(
            min_spaces,
            max_spaces,
            min_line_feeds,
            keep_line_breaks,
            keep_blank_lines,
            0,
        )
    }

    pub fn create_spacing_with_pref_line_feeds(
        min_spaces: i32,
        max_spaces: i32,
        min_line_feeds: i32,
        keep_line_breaks: bool,
        keep_blank_lines: i32,
        pref_line_feeds: i32,
    ) -> Spacing {
        Spacing::new(
            min_spaces,
            max_spaces,
            min_line_feeds,
            false,
            false,
            keep_line_breaks,
            keep_blank_lines,
            false,
            pref_line_feeds,
        )
    }

    /// Spacing the formatter does not change.
    pub fn read_only() -> Spacing {
        Spacing::new(0, 0, 0, true, false, true, 0, false, 0)
    }

    /// Spacing that requires a line break if `dependency` spans several lines.
    pub fn create_dependent_lf_spacing(
        min_spaces: i32,
        max_spaces: i32,
        dependency: TextRange,
        keep_line_breaks: bool,
        keep_blank_lines: i32,
        rule: DependentSpacingRule,
    ) -> Spacing {
        Spacing::create_dependent_lf_spacing_for_ranges(
            min_spaces,
            max_spaces,
            vec![dependency],
            keep_line_breaks,
            keep_blank_lines,
            rule,
        )
    }

    pub fn create_dependent_lf_spacing_for_ranges(
        min_spaces: i32,
        max_spaces: i32,
        dependencies: Vec<TextRange>,
        keep_line_breaks: bool,
        keep_blank_lines: i32,
        rule: DependentSpacingRule,
    ) -> Spacing {
        let mut spacing = Spacing::new(
            min_spaces,
            max_spaces,
            0,
            false,
            false,
            keep_line_breaks,
            keep_blank_lines,
            false,
            0,
        );
        spacing.dependency = Some(Arc::new(SpacingDependency {
            ranges: dependencies,
            rule,
        }));
        spacing
    }

    /// Spacing that never joins blocks that were separated nor separates joined ones.
    pub fn create_safe_spacing(keep_line_breaks: bool, keep_blank_lines: i32) -> Spacing {
        Spacing::new(
            0,
            0,
            0,
            false,
            true,
            keep_line_breaks,
            keep_blank_lines,
            false,
            0,
        )
    }

    /// Spacing that keeps the second block in the first column if it was there.
    pub fn create_keeping_first_column_spacing(
        min_spaces: i32,
        max_spaces: i32,
        keep_line_breaks: bool,
        keep_blank_lines: i32,
    ) -> Spacing {
        Spacing::new(
            min_spaces,
            max_spaces,
            -1,
            false,
            false,
            keep_line_breaks,
            keep_blank_lines,
            true,
            0,
        )
    }

    pub fn min_spaces(&self) -> i32 {
        self.min_spaces
    }

    pub fn max_spaces(&self) -> i32 {
        self.max_spaces
    }

    pub fn is_read_only(&self) -> bool {
        self.read_only
    }

    pub fn keep_line_breaks(&self) -> bool {
        self.keep_line_breaks
    }

    /// The minimal line feeds given whether the dependency (if any) is triggered.
    fn effective_min_line_feeds(&self, triggered: bool) -> i32 {
        match &self.dependency {
            Some(dependency) if triggered => dependency
                .rule
                .min_line_feeds
                .or(dependency.rule.max_line_feeds)
                .unwrap_or(self.min_line_feeds),
            _ => self.min_line_feeds,
        }
    }

    fn effective_keep_blank_lines(&self, triggered: bool) -> i32 {
        match &self.dependency {
            Some(dependency) if triggered && dependency.rule.max_line_feeds.is_some() => 0,
            _ => self.keep_blank_lines,
        }
    }
}

/// What a block expects of a child inserted at an index, IntelliJ's `ChildAttributes`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChildAttributes {
    pub child_indent: Option<Indent>,
    pub alignment: Option<Alignment>,
    delegate: Option<ChildAttributesDelegate>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ChildAttributesDelegate {
    PrevChild,
    NextChild,
}

impl ChildAttributes {
    pub fn new(child_indent: Option<Indent>, alignment: Option<Alignment>) -> ChildAttributes {
        ChildAttributes {
            child_indent,
            alignment,
            delegate: None,
        }
    }

    /// The attributes are those of the last child of the previous child.
    pub fn delegate_to_prev_child() -> ChildAttributes {
        ChildAttributes {
            delegate: Some(ChildAttributesDelegate::PrevChild),
            ..ChildAttributes::new(None, None)
        }
    }

    /// The attributes are those of the first child of the next child.
    pub fn delegate_to_next_child() -> ChildAttributes {
        ChildAttributes {
            delegate: Some(ChildAttributesDelegate::NextChild),
            ..ChildAttributes::new(None, None)
        }
    }
}

/// A node of the formatting model, IntelliJ's `Block`.
pub trait Block {
    fn text_range(&self) -> TextRange;

    /// The kind of the syntax node of the block, for [`SpacingBuilder`] rules.
    fn node_kind(&self) -> Option<RawSyntaxKind> {
        None
    }

    /// The syntax element backing the block, IntelliJ's `(block as? ASTBlock)?.node`.
    fn ast_node(&self) -> Option<SyntaxElement> {
        None
    }

    fn sub_blocks(&self) -> Vec<Box<dyn Block>>;

    fn wrap(&self) -> Option<Wrap> {
        None
    }

    /// `None` means [`Indent::continuation_without_first`].
    fn indent(&self) -> Option<Indent> {
        None
    }

    fn alignment(&self) -> Option<Alignment> {
        None
    }

    /// The spacing between neighbouring children; `child1` is `None` for the first block of the
    /// file.
    fn spacing(&self, child1: Option<&dyn Block>, child2: &dyn Block) -> Option<Spacing>;

    fn child_attributes(&self, new_child_index: usize) -> ChildAttributes;

    /// Whether the block is unfinished, e.g. lacks its closing brace.
    fn is_incomplete(&self) -> bool;

    fn is_leaf(&self) -> bool;
}

/// A syntax kind or a set of them in [`SpacingBuilder`] rules.
pub trait KindSet {
    fn into_token_set(self) -> TokenSet;
}

impl KindSet for RawSyntaxKind {
    fn into_token_set(self) -> TokenSet {
        TokenSet::EMPTY.with(self)
    }
}

impl KindSet for TokenSet {
    fn into_token_set(self) -> TokenSet {
        self
    }
}

#[derive(Debug, Clone, Copy)]
struct RuleCondition {
    parent: Option<TokenSet>,
    left: Option<TokenSet>,
    right: Option<TokenSet>,
}

impl RuleCondition {
    fn matches(&self, parent: RawSyntaxKind, left: RawSyntaxKind, right: RawSyntaxKind) -> bool {
        self.parent.is_none_or(|it| it.contains(parent))
            && self.left.is_none_or(|it| it.contains(left))
            && self.right.is_none_or(|it| it.contains(right))
    }
}

#[derive(Debug, Clone)]
struct SpacingRule {
    condition: RuleCondition,
    min_spaces: i32,
    max_spaces: i32,
    min_line_feeds: i32,
    keep_line_breaks: bool,
    keep_blank_lines: i32,
    parent_dependent: bool,
}

impl SpacingRule {
    fn create_spacing(&self, parent_range: TextRange) -> Spacing {
        if self.parent_dependent {
            Spacing::create_dependent_lf_spacing(
                self.min_spaces,
                self.max_spaces,
                parent_range,
                self.keep_line_breaks,
                self.keep_blank_lines,
                DependentSpacingRule::DEFAULT,
            )
        } else {
            Spacing::create_spacing(
                self.min_spaces,
                self.max_spaces,
                self.min_line_feeds,
                self.keep_line_breaks,
                self.keep_blank_lines,
            )
        }
    }
}

/// Declarative spacing rules over syntax kinds, IntelliJ's `SpacingBuilder`. Rules defined
/// earlier take precedence.
#[derive(Debug, Clone)]
pub struct SpacingBuilder {
    keep_line_breaks: bool,
    keep_blank_lines_in_code: i32,
    keep_blank_lines_in_declarations: i32,
    rules: Vec<SpacingRule>,
}

impl SpacingBuilder {
    pub fn new(settings: &CommonCodeStyleSettings) -> SpacingBuilder {
        SpacingBuilder {
            keep_line_breaks: settings.keep_line_breaks,
            keep_blank_lines_in_code: settings.keep_blank_lines_in_code,
            keep_blank_lines_in_declarations: settings.keep_blank_lines_in_declarations,
            rules: Vec::new(),
        }
    }

    fn rule(self, conditions: Vec<RuleCondition>) -> RuleBuilder {
        RuleBuilder {
            builder: self,
            conditions,
        }
    }

    fn cond(
        parent: Option<TokenSet>,
        left: Option<TokenSet>,
        right: Option<TokenSet>,
    ) -> RuleCondition {
        RuleCondition {
            parent,
            left,
            right,
        }
    }

    pub fn after(self, left: impl KindSet) -> RuleBuilder {
        self.rule(vec![Self::cond(None, Some(left.into_token_set()), None)])
    }

    pub fn after_inside(self, left: impl KindSet, parent: impl KindSet) -> RuleBuilder {
        let condition = Self::cond(
            Some(parent.into_token_set()),
            Some(left.into_token_set()),
            None,
        );
        self.rule(vec![condition])
    }

    pub fn before(self, right: impl KindSet) -> RuleBuilder {
        self.rule(vec![Self::cond(None, None, Some(right.into_token_set()))])
    }

    pub fn before_inside(self, right: impl KindSet, parent: impl KindSet) -> RuleBuilder {
        let condition = Self::cond(
            Some(parent.into_token_set()),
            None,
            Some(right.into_token_set()),
        );
        self.rule(vec![condition])
    }

    pub fn between(self, left: impl KindSet, right: impl KindSet) -> RuleBuilder {
        let condition = Self::cond(
            None,
            Some(left.into_token_set()),
            Some(right.into_token_set()),
        );
        self.rule(vec![condition])
    }

    pub fn between_inside(
        self,
        left: impl KindSet,
        right: impl KindSet,
        parent: impl KindSet,
    ) -> RuleBuilder {
        let condition = Self::cond(
            Some(parent.into_token_set()),
            Some(left.into_token_set()),
            Some(right.into_token_set()),
        );
        self.rule(vec![condition])
    }

    pub fn within_pair(self, first: impl KindSet, second: impl KindSet) -> RuleBuilder {
        self.rule(vec![
            Self::cond(None, Some(first.into_token_set()), None),
            Self::cond(None, None, Some(second.into_token_set())),
        ])
    }

    pub fn within_pair_inside(
        self,
        first: impl KindSet,
        second: impl KindSet,
        parent: impl KindSet,
    ) -> RuleBuilder {
        let parent = Some(parent.into_token_set());
        self.rule(vec![
            Self::cond(parent, Some(first.into_token_set()), None),
            Self::cond(parent, None, Some(second.into_token_set())),
        ])
    }

    pub fn around(self, kinds: impl KindSet) -> RuleBuilder {
        let kinds = Some(kinds.into_token_set());
        self.rule(vec![
            Self::cond(None, None, kinds),
            Self::cond(None, kinds, None),
        ])
    }

    pub fn around_inside(self, kinds: impl KindSet, parent: impl KindSet) -> RuleBuilder {
        let kinds = Some(kinds.into_token_set());
        let parent = Some(parent.into_token_set());
        self.rule(vec![
            Self::cond(parent, None, kinds),
            Self::cond(parent, kinds, None),
        ])
    }

    /// Adds the rules of `other` after the rules of this builder.
    pub fn append(mut self, other: SpacingBuilder) -> SpacingBuilder {
        self.rules.extend(other.rules);
        self
    }

    pub fn spacing_for_kinds(
        &self,
        parent_range: TextRange,
        parent: RawSyntaxKind,
        left: RawSyntaxKind,
        right: RawSyntaxKind,
    ) -> Option<Spacing> {
        self.rules
            .iter()
            .find(|rule| rule.condition.matches(parent, left, right))
            .map(|rule| rule.create_spacing(parent_range))
    }

    /// The spacing between `child1` and `child2` in `parent`; all three need node kinds.
    pub fn spacing(
        &self,
        parent: &dyn Block,
        child1: Option<&dyn Block>,
        child2: &dyn Block,
    ) -> Option<Spacing> {
        self.spacing_for_kinds(
            parent.text_range(),
            parent.node_kind()?,
            child1?.node_kind()?,
            child2.node_kind()?,
        )
    }
}

/// The spacing of the conditions of a rule, IntelliJ's `SpacingBuilder.RuleBuilder`.
pub struct RuleBuilder {
    builder: SpacingBuilder,
    conditions: Vec<RuleCondition>,
}

impl RuleBuilder {
    fn add(
        mut self,
        min_spaces: i32,
        max_spaces: i32,
        min_line_feeds: i32,
        keep_line_breaks: bool,
        keep_blank_lines: i32,
        parent_dependent: bool,
    ) -> SpacingBuilder {
        for condition in self.conditions {
            self.builder.rules.push(SpacingRule {
                condition,
                min_spaces,
                max_spaces,
                min_line_feeds,
                keep_line_breaks,
                keep_blank_lines,
                parent_dependent,
            });
        }
        self.builder
    }

    pub fn none(self) -> SpacingBuilder {
        self.spaces(0)
    }

    pub fn space_if(self, option: bool) -> SpacingBuilder {
        self.spaces(i32::from(option))
    }

    pub fn space_if_with_parent_dependent_lf(
        self,
        option: bool,
        use_parent_dependent_lf_spacing: bool,
    ) -> SpacingBuilder {
        self.spaces_with_parent_dependent_lf(i32::from(option), use_parent_dependent_lf_spacing)
    }

    pub fn spaces(self, count: i32) -> SpacingBuilder {
        self.spaces_with_parent_dependent_lf(count, false)
    }

    pub fn spaces_with_parent_dependent_lf(
        self,
        count: i32,
        use_parent_dependent_lf_spacing: bool,
    ) -> SpacingBuilder {
        let keep_line_breaks = self.builder.keep_line_breaks;
        let keep_blank_lines = self.builder.keep_blank_lines_in_code;
        if use_parent_dependent_lf_spacing {
            self.parent_dependent_lf_spacing(count, count, keep_line_breaks, keep_blank_lines)
        } else {
            self.spacing(count, count, 0, keep_line_breaks, keep_blank_lines)
        }
    }

    pub fn blank_lines(self, count: i32) -> SpacingBuilder {
        let keep_line_breaks = self.builder.keep_line_breaks;
        let keep_blank_lines = self.builder.keep_blank_lines_in_declarations;
        self.add(0, 0, count + 1, keep_line_breaks, keep_blank_lines, false)
    }

    pub fn line_break_in_code_if(self, option: bool) -> SpacingBuilder {
        if option {
            self.line_break_in_code()
        } else {
            self.builder
        }
    }

    pub fn line_break_in_code(self) -> SpacingBuilder {
        let keep_line_breaks = self.builder.keep_line_breaks;
        let keep_blank_lines = self.builder.keep_blank_lines_in_code;
        self.add(1, 0, 1, keep_line_breaks, keep_blank_lines, false)
    }

    pub fn line_break_or_force_space(self, line_break: bool, space: bool) -> SpacingBuilder {
        if line_break {
            return self.line_break_in_code();
        }
        let count = i32::from(space);
        self.spacing(count, count, 0, false, 0)
    }

    pub fn spacing(
        self,
        min_spaces: i32,
        max_spaces: i32,
        min_line_feeds: i32,
        keep_line_breaks: bool,
        keep_blank_lines: i32,
    ) -> SpacingBuilder {
        self.add(
            min_spaces,
            max_spaces,
            min_line_feeds,
            keep_line_breaks,
            keep_blank_lines,
            false,
        )
    }

    pub fn parent_dependent_lf_spacing(
        self,
        min_spaces: i32,
        max_spaces: i32,
        keep_line_breaks: bool,
        keep_blank_lines: i32,
    ) -> SpacingBuilder {
        self.add(
            min_spaces,
            max_spaces,
            1,
            keep_line_breaks,
            keep_blank_lines,
            true,
        )
    }
}

struct Node<'b> {
    block: Option<Box<dyn Block + 'b>>,
    range: TextRange,
    indent: Indent,
    alignment: Option<usize>,
    wrap: Option<usize>,
    parent: Option<usize>,
    children: Vec<usize>,
    first_leaf: usize,
    last_leaf: usize,
}

struct Gap {
    range: TextRange,
    spacing: Option<Spacing>,
    /// Whether the gap consists of whitespace only and may be changed.
    editable: bool,
    line_feeds: i32,
    /// The columns after the last line feed, or all columns without line feeds.
    spaces: i32,
}

#[derive(Debug, Clone, Copy, Default)]
struct WhiteSpace {
    line_feeds: i32,
    indent_spaces: i32,
    spaces: i32,
}

impl WhiteSpace {
    fn total_spaces(&self) -> i32 {
        self.indent_spaces + self.spaces
    }

    fn indent(&self) -> IndentData {
        IndentData::new(self.indent_spaces, self.spaces)
    }
}

struct WrapInfo {
    kind: WrapType,
    wrap_first_element: bool,
    first_node: usize,
}

#[derive(Default)]
struct Decisions {
    active_wraps: Vec<bool>,
    wrapped_nodes: Vec<bool>,
    forced_dependencies: Vec<Option<bool>>,
    alignment_min_columns: Vec<i32>,
}

impl Decisions {
    fn new(model: &FormattingModel<'_>) -> Decisions {
        Decisions {
            active_wraps: model
                .wraps
                .iter()
                .map(|wrap| wrap.kind == WrapType::Always)
                .collect(),
            wrapped_nodes: vec![false; model.nodes.len()],
            forced_dependencies: vec![None; model.gaps.len()],
            alignment_min_columns: vec![0; model.alignment_keys.len()],
        }
    }
}

/// Why a layout pass stopped early.
enum Restart {
    /// A chop-down wrap has to be activated.
    ActivateWrap(usize),
    /// The block with a normal wrap has to be wrapped.
    Wrap(usize),
    /// The blocks of an alignment allowing backward shift must start at least at a column.
    ShiftAlignment(usize, i32),
}

struct Layout {
    white_spaces: Vec<WhiteSpace>,
    start_columns: Vec<i32>,
    line_indents: Vec<IndentData>,
    can_use_first_child_indent: Vec<bool>,
    /// The first laid out node of each alignment, the one the later blocks are aligned to.
    alignment_anchors: Vec<Option<usize>>,
    /// The last laid out leaf of each alignment.
    alignment_last_leaves: Vec<Option<usize>>,
    used_dependencies: Vec<Option<bool>>,
}

/// Lays out the whitespace between the leaves of a block tree.
pub struct FormattingModel<'b> {
    root: &'b dyn Block,
    text: &'b str,
    settings: CommonCodeStyleSettings,
    nodes: Vec<Node<'b>>,
    leaves: Vec<usize>,
    gaps: Vec<Gap>,
    alignment_keys: Vec<usize>,
    alignment_backward_shift: Vec<bool>,
    wraps: Vec<WrapInfo>,
    pending_spacing: Option<Option<Spacing>>,
}

impl<'b> FormattingModel<'b> {
    pub fn new(
        root: &'b dyn Block,
        text: &'b str,
        settings: &CommonCodeStyleSettings,
    ) -> FormattingModel<'b> {
        let mut model = FormattingModel {
            root,
            text,
            settings: settings.clone(),
            nodes: Vec::new(),
            leaves: Vec::new(),
            gaps: Vec::new(),
            alignment_keys: Vec::new(),
            alignment_backward_shift: Vec::new(),
            wraps: Vec::new(),
            pending_spacing: None,
        };
        let mut wrap_ids = FxHashMap::default();
        model.build(None, None, &mut wrap_ids);
        model
    }

    fn block(&self, node: usize) -> &dyn Block {
        match &self.nodes[node].block {
            Some(block) => block.as_ref(),
            None => self.root,
        }
    }

    /// Adds the node of `block` (the root if `None`) and its subtree.
    fn build(
        &mut self,
        block: Option<Box<dyn Block + 'b>>,
        parent: Option<usize>,
        wrap_ids: &mut FxHashMap<usize, usize>,
    ) -> Option<usize> {
        let block_ref: &dyn Block = block.as_deref().unwrap_or(self.root);
        let range = block_ref.text_range();
        let previous_end = self.leaves.last().map(|&leaf| self.nodes[leaf].range.end());
        if range.is_empty() || previous_end.is_some_and(|end| range.start() < end) {
            return None;
        }
        let id = self.nodes.len();
        let indent = block_ref
            .indent()
            .unwrap_or(Indent::continuation_without_first());
        let alignment = block_ref.alignment().map(|alignment| {
            let key = alignment.key();
            match self.alignment_keys.iter().position(|&it| it == key) {
                Some(index) => index,
                None => {
                    self.alignment_keys.push(key);
                    self.alignment_backward_shift
                        .push(alignment.0.allow_backward_shift);
                    self.alignment_keys.len() - 1
                }
            }
        });
        let wrap = block_ref.wrap().map(|wrap| {
            *wrap_ids.entry(wrap.key()).or_insert_with(|| {
                self.wraps.push(WrapInfo {
                    kind: wrap.0.kind,
                    wrap_first_element: wrap.0.wrap_first_element,
                    first_node: id,
                });
                self.wraps.len() - 1
            })
        });
        let children = if block_ref.is_leaf() {
            Vec::new()
        } else {
            block_ref.sub_blocks()
        };
        self.nodes.push(Node {
            block,
            range,
            indent,
            alignment,
            wrap,
            parent,
            children: Vec::new(),
            first_leaf: self.leaves.len(),
            last_leaf: self.leaves.len(),
        });
        let mut previous: Option<usize> = None;
        for child in children {
            if previous.is_some() || self.leaves.is_empty() {
                let left = previous.map(|node| self.block(node));
                let spacing = self.block(id).spacing(left, child.as_ref());
                self.pending_spacing = Some(spacing);
            }
            if let Some(child_id) = self.build(Some(child), Some(id), wrap_ids) {
                self.nodes[id].children.push(child_id);
                previous = Some(child_id);
            }
        }
        if self.nodes[id].children.is_empty() {
            let root_start = self.root.text_range().start();
            let gap_start = previous_end.unwrap_or(root_start).min(range.start());
            self.push_leaf(id, TextRange::new(gap_start, range.start()));
        }
        self.nodes[id].last_leaf = self.leaves.len() - 1;
        Some(id)
    }

    fn push_leaf(&mut self, node: usize, gap: TextRange) {
        let text = &self.text[gap];
        let editable = text.chars().all(|c| matches!(c, ' ' | '\t' | '\n' | '\r'));
        let line_feeds = text.matches('\n').count() as i32;
        let last_line = text.rsplit('\n').next().unwrap_or_default();
        let spaces = self.columns(last_line);
        self.gaps.push(Gap {
            range: gap,
            spacing: self.pending_spacing.take().flatten(),
            editable,
            line_feeds,
            spaces,
        });
        self.nodes[node].first_leaf = self.leaves.len();
        self.leaves.push(node);
    }

    fn columns(&self, text: &str) -> i32 {
        let tab_size = self.settings.indent_options.tab_size.max(1) as i32;
        text.chars().fold(0, |column, c| match c {
            '\t' => (column / tab_size + 1) * tab_size,
            '\r' => column,
            _ => column + 1,
        })
    }

    fn leaf_range(&self, leaf: usize) -> TextRange {
        self.nodes[self.leaves[leaf]].range
    }

    /// The nodes starting at `leaf`, innermost first.
    fn nodes_starting_at(&self, leaf: usize) -> impl Iterator<Item = usize> + '_ {
        let start = self.leaf_range(leaf).start();
        std::iter::successors(Some(self.leaves[leaf]), |&node| self.nodes[node].parent)
            .take_while(move |&node| self.nodes[node].range.start() == start)
    }

    /// The whitespace edits formatting `ranges` (the whole tree if empty).
    pub fn format(&self, ranges: &[TextRange]) -> TextEdit {
        self.format_with(ranges, false)
    }

    /// Like [`FormattingModel::format`], also shifting the lines inside a multi-line leaf block
    /// along with the indent of its first line, as formatting a document does.
    pub fn format_document(&self, ranges: &[TextRange]) -> TextEdit {
        self.format_with(ranges, true)
    }

    fn format_with(&self, ranges: &[TextRange], shift_indent_inside: bool) -> TextEdit {
        let layout = self.compute_layout(Some(ranges));
        let mut indels = Vec::new();
        for (leaf, (gap, white_space)) in self.gaps.iter().zip(&layout.white_spaces).enumerate() {
            let read_only = gap.spacing.as_ref().is_some_and(Spacing::is_read_only);
            if !gap.editable || read_only || !Self::in_scope(Some(ranges), gap) {
                continue;
            }
            let original = &self.text[gap.range];
            let new_text = self.generate_white_space(white_space);
            if new_text == original {
                continue;
            }
            let leaf_range = self.leaf_range(leaf);
            let shifted_leaf = (shift_indent_inside && (white_space.line_feeds > 0 || leaf == 0))
                .then(|| self.shift_indent_inside(leaf, original, &new_text))
                .flatten();
            indels.push(Indel::replace(gap.range, new_text));
            if let Some(shifted) = shifted_leaf {
                indels.push(Indel::replace(leaf_range, shifted));
            }
        }
        TextEdit::from_indels(indels).expect("invariant: gaps are ordered and disjoint")
    }

    fn compute_layout(&self, scope: Option<&[TextRange]>) -> Layout {
        let mut decisions = Decisions::new(self);
        let mut layout = self.layout(scope, &decisions);
        for _ in 0..MAX_ITERATIONS {
            if let Err(restart) = &layout.1 {
                match *restart {
                    Restart::ActivateWrap(wrap) => decisions.active_wraps[wrap] = true,
                    Restart::Wrap(node) => decisions.wrapped_nodes[node] = true,
                    Restart::ShiftAlignment(alignment, column) => {
                        decisions.alignment_min_columns[alignment] = column;
                    }
                }
                layout = self.layout(scope, &decisions);
                continue;
            }
            let mut changed = false;
            for (gap_index, gap) in self.gaps.iter().enumerate() {
                let Some(dependency) = gap.spacing.as_ref().and_then(|it| it.dependency.as_ref())
                else {
                    continue;
                };
                if decisions.forced_dependencies[gap_index].is_some() {
                    continue;
                }
                let contains_line_feeds = self.dependency_contains_line_feeds(
                    &dependency.ranges,
                    &layout.0.white_spaces,
                    self.gaps.len(),
                );
                if Some(contains_line_feeds) != layout.0.used_dependencies[gap_index] {
                    decisions.forced_dependencies[gap_index] = Some(contains_line_feeds);
                    changed = true;
                }
            }
            if !changed {
                break;
            }
            layout = self.layout(scope, &decisions);
        }
        layout.0
    }

    /// Whether formatting `scope` may change `gap`: `None` changes nothing, an empty slice
    /// everything, otherwise the gaps touching one of the ranges.
    fn in_scope(scope: Option<&[TextRange]>, gap: &Gap) -> bool {
        match scope {
            None => false,
            Some([]) => true,
            Some(ranges) => ranges.iter().any(|range| range.intersects(gap.range)),
        }
    }

    fn layout(
        &self,
        scope: Option<&[TextRange]>,
        decisions: &Decisions,
    ) -> (Layout, Result<(), Restart>) {
        let mut layout = Layout {
            white_spaces: Vec::with_capacity(self.gaps.len()),
            start_columns: Vec::with_capacity(self.gaps.len()),
            line_indents: Vec::with_capacity(self.gaps.len()),
            can_use_first_child_indent: vec![true; self.nodes.len()],
            alignment_anchors: vec![None; self.alignment_keys.len()],
            alignment_last_leaves: vec![None; self.alignment_keys.len()],
            used_dependencies: vec![None; self.gaps.len()],
        };
        let line_start_before_root = self.gaps.first().is_none_or(|gap| {
            let start = usize::from(gap.range.start());
            start == 0 || self.text[..start].ends_with('\n')
        });
        let mut column = 0;
        let mut line_indent = IndentData::default();
        let mut line_start_leaf = 0;
        for (leaf, gap) in self.gaps.iter().enumerate() {
            let mut ws = WhiteSpace {
                line_feeds: gap.line_feeds,
                indent_spaces: 0,
                spaces: gap.spaces,
            };
            let modifiable = gap.editable
                && !gap.spacing.as_ref().is_some_and(Spacing::is_read_only)
                && Self::in_scope(scope, gap);
            if modifiable {
                let before = gap.line_feeds == 0 && gap.spaces == 0;
                if let Some(spacing) = &gap.spacing {
                    let triggered =
                        self.is_dependency_triggered(leaf, spacing, decisions, &mut layout);
                    self.arrange_line_feeds(&mut ws, spacing, triggered);
                } else if leaf == 0 {
                    ws.line_feeds = 0;
                    ws.spaces = 0;
                }
                if ws.line_feeds == 0 && leaf > 0 && self.should_wrap(leaf, decisions) {
                    ws.line_feeds = 1;
                }
                if ws.line_feeds > 0 {
                    layout.white_spaces.push(ws);
                    let indent = self.leaf_indent(leaf, &mut layout);
                    let keeps_first_column = gap.spacing.as_ref().is_some_and(|it| {
                        it.keep_first_column && gap.line_feeds > 0 && gap.spaces == 0
                    });
                    let indent = if keeps_first_column {
                        IndentData::default()
                    } else {
                        indent
                    };
                    let indent = self.aligned_line_indent(leaf, indent, &layout, decisions);
                    layout.white_spaces.pop();
                    ws.indent_spaces = indent.indent_spaces.max(0);
                    ws.spaces = indent.spaces.max(0);
                } else if leaf > 0 || !line_start_before_root {
                    if let Some(spacing) = &gap.spacing {
                        arrange_spaces(&mut ws, spacing, gap.spaces > 0);
                    }
                    // Blocks not starting a line are only aligned by alignments allowing
                    // backward shift, and only to blocks on previous lines.
                    if let Some(alignment) = self.leaf_alignment(leaf).filter(|&alignment| {
                        self.alignment_backward_shift[alignment]
                            && layout.alignment_last_leaves[alignment]
                                .is_none_or(|last| last < line_start_leaf)
                    }) {
                        let current = column + ws.spaces;
                        let anchor_column = self.alignment_column(alignment, &layout);
                        let target = anchor_column
                            .unwrap_or(0)
                            .max(decisions.alignment_min_columns[alignment]);
                        if current < target {
                            ws.spaces += target - current;
                        } else if anchor_column.is_some_and(|anchor| current > anchor)
                            && self.alignment_backward_shift[alignment]
                            && current > decisions.alignment_min_columns[alignment]
                        {
                            return (layout, Err(Restart::ShiftAlignment(alignment, current)));
                        }
                    }
                }
                if gap.spacing.as_ref().is_some_and(|it| it.safe) {
                    let after = ws.line_feeds == 0 && ws.total_spaces() == 0;
                    if before && !after {
                        ws = WhiteSpace::default();
                    } else if !before && after {
                        ws.spaces = 1;
                    }
                }
            } else if ws.line_feeds > 0 {
                ws = WhiteSpace {
                    line_feeds: gap.line_feeds,
                    indent_spaces: gap.spaces,
                    spaces: 0,
                };
            }
            let starts_line = ws.line_feeds > 0 || leaf == 0 && line_start_before_root;
            let start_column = if starts_line {
                line_indent = ws.indent();
                line_start_leaf = leaf;
                ws.total_spaces()
            } else {
                column + ws.total_spaces()
            };
            layout.white_spaces.push(ws);
            layout.start_columns.push(start_column);
            layout.line_indents.push(line_indent);
            for node in self.nodes_starting_at(leaf) {
                if let Some(alignment) = self.nodes[node].alignment {
                    layout.alignment_anchors[alignment].get_or_insert(node);
                    layout.alignment_last_leaves[alignment] = Some(leaf);
                }
            }
            let leaf_text = &self.text[self.leaf_range(leaf)];
            column = match leaf_text.rfind('\n') {
                Some(index) => self.columns(&leaf_text[index + 1..]),
                None => start_column + self.columns(leaf_text),
            };
            if column > self.settings.right_margin as i32
                && let Some(candidate) =
                    self.wrap_candidate(line_start_leaf, leaf, decisions, scope)
            {
                return (layout, Err(candidate));
            }
        }
        (layout, Ok(()))
    }

    fn is_dependency_triggered(
        &self,
        leaf: usize,
        spacing: &Spacing,
        decisions: &Decisions,
        layout: &mut Layout,
    ) -> bool {
        let Some(dependency) = &spacing.dependency else {
            return false;
        };
        let contains_line_feeds = decisions.forced_dependencies[leaf].unwrap_or_else(|| {
            self.dependency_contains_line_feeds(&dependency.ranges, &layout.white_spaces, leaf)
        });
        layout.used_dependencies[leaf] = Some(contains_line_feeds);
        (dependency.rule.trigger == DependentSpacingTrigger::HasLineFeeds) == contains_line_feeds
    }

    /// Whether one of `ranges` spans several lines, IntelliJ's
    /// `BlockRangesMap.containsLineFeedsOrTooLong`. Gaps before `formatted_until` are taken from
    /// `white_spaces`, the others from the original text.
    fn dependency_contains_line_feeds(
        &self,
        ranges: &[TextRange],
        white_spaces: &[WhiteSpace],
        formatted_until: usize,
    ) -> bool {
        let gap_line_feeds = |leaf: usize| {
            if leaf < formatted_until && leaf < white_spaces.len() {
                white_spaces[leaf].line_feeds
            } else {
                self.gaps[leaf].line_feeds
            }
        };
        ranges.iter().any(|range| {
            let first = self
                .leaves
                .partition_point(|&node| self.nodes[node].range.start() < range.start());
            if first == self.leaves.len() || self.leaf_range(first).start() != range.start() {
                return false;
            }
            let start = u32::from(range.start());
            let mut leaf = first;
            while leaf < self.leaves.len() && self.leaf_range(leaf).end() < range.end() {
                let leaf_range = self.leaf_range(leaf);
                if self.text[leaf_range].contains('\n')
                    || u32::from(leaf_range.start()) - start > MAX_RIGHT_MARGIN
                {
                    return true;
                }
                leaf += 1;
                if leaf < self.leaves.len()
                    && self.gaps[leaf].range.end() <= range.end()
                    && gap_line_feeds(leaf) > 0
                {
                    return true;
                }
            }
            false
        })
    }

    fn arrange_line_feeds(&self, ws: &mut WhiteSpace, spacing: &Spacing, triggered: bool) {
        let min_line_feeds = spacing.effective_min_line_feeds(triggered);
        let keep_blank_lines = spacing.effective_keep_blank_lines(triggered);
        if min_line_feeds >= 0 && ws.line_feeds < min_line_feeds {
            ws.line_feeds = min_line_feeds;
        }
        if ws.line_feeds > 0 {
            if keep_blank_lines > 0 {
                if ws.line_feeds > keep_blank_lines {
                    ws.line_feeds = keep_blank_lines + 1;
                }
            } else if ws.line_feeds > min_line_feeds {
                if spacing.keep_line_breaks {
                    ws.line_feeds = min_line_feeds.max(1);
                } else {
                    ws.line_feeds = min_line_feeds.max(0);
                    if ws.line_feeds == 0 {
                        ws.spaces = 0;
                    }
                }
            }
            if ws.line_feeds == 1 && min_line_feeds == 0 && !spacing.keep_line_breaks {
                ws.line_feeds = 0;
                ws.spaces = 0;
            }
            if ws.line_feeds > 0 && ws.line_feeds < spacing.pref_line_feeds {
                ws.line_feeds = spacing.pref_line_feeds;
            }
        }
    }

    fn should_wrap(&self, leaf: usize, decisions: &Decisions) -> bool {
        self.nodes_starting_at(leaf).any(|node| {
            let Some(wrap) = self.nodes[node].wrap else {
                return false;
            };
            let info = &self.wraps[wrap];
            match info.kind {
                WrapType::None => false,
                WrapType::Normal => decisions.wrapped_nodes[node],
                WrapType::Always | WrapType::ChopDownIfLong => {
                    decisions.active_wraps[wrap]
                        && (node != info.first_node || info.wrap_first_element)
                }
            }
        })
    }

    /// The closest place before `leaf` on its line where a wrap can break the line.
    fn wrap_candidate(
        &self,
        line_start_leaf: usize,
        leaf: usize,
        decisions: &Decisions,
        scope: Option<&[TextRange]>,
    ) -> Option<Restart> {
        for candidate in (line_start_leaf + 1..=leaf).rev() {
            let gap = &self.gaps[candidate];
            if !gap.editable
                || gap.spacing.as_ref().is_some_and(Spacing::is_read_only)
                || !Self::in_scope(scope, gap)
            {
                continue;
            }
            for node in self.nodes_starting_at(candidate) {
                let Some(wrap) = self.nodes[node].wrap else {
                    continue;
                };
                let info = &self.wraps[wrap];
                match info.kind {
                    WrapType::Normal if !decisions.wrapped_nodes[node] => {
                        return Some(Restart::Wrap(node));
                    }
                    WrapType::ChopDownIfLong if !decisions.active_wraps[wrap] => {
                        return Some(Restart::ActivateWrap(wrap));
                    }
                    _ => {}
                }
            }
        }
        None
    }

    fn starts_new_line(&self, node: usize, layout: &Layout) -> bool {
        layout
            .white_spaces
            .get(self.nodes[node].first_leaf)
            .is_some_and(|ws| ws.line_feeds > 0)
    }

    fn white_space_indent(&self, node: usize, layout: &Layout) -> IndentData {
        layout
            .white_spaces
            .get(self.nodes[node].first_leaf)
            .map_or_else(IndentData::default, WhiteSpace::indent)
    }

    /// The columns before the start of `node` on its line, IntelliJ's
    /// `getNumberOfSymbolsBeforeBlock`.
    fn symbols_before(&self, node: usize, layout: &Layout) -> IndentData {
        let leaf = self.nodes[node].first_leaf;
        match (
            layout.white_spaces.get(leaf),
            layout.start_columns.get(leaf),
        ) {
            (Some(ws), _) if ws.line_feeds > 0 => ws.indent(),
            (Some(_), Some(&column)) => {
                let line_indent = layout.line_indents[leaf];
                IndentData::new(
                    line_indent.indent_spaces,
                    column - line_indent.indent_spaces,
                )
            }
            _ => IndentData::default(),
        }
    }

    fn indent_value(&self, node: usize, target_start: Option<TextSize>) -> IndentData {
        let options = &self.settings.indent_options;
        let indent = self.nodes[node].indent;
        match indent.kind {
            IndentKind::Continuation => IndentData::new(options.continuation_indent_size as i32, 0),
            IndentKind::ContinuationWithoutFirst => {
                let start = self.nodes[node].range.start();
                let parent_start = self.nodes[node]
                    .parent
                    .map(|parent| self.nodes[parent].range.start());
                if parent_start != Some(start) && Some(start) == target_start {
                    IndentData::new(options.continuation_indent_size as i32, 0)
                } else {
                    IndentData::default()
                }
            }
            IndentKind::Label => IndentData::new(options.label_indent_size, 0),
            IndentKind::None => IndentData::default(),
            IndentKind::Spaces(spaces) => IndentData::new(spaces, 0),
            IndentKind::OutdentNormal => IndentData::new(-(options.indent_size as i32), 0),
            IndentKind::OutdentSpaces(spaces) => IndentData::new(0, -spaces),
            IndentKind::Normal => IndentData::new(options.indent_size as i32, 0),
        }
    }

    fn indent_already_used_before(&self, parent: usize, child: usize, layout: &Layout) -> bool {
        self.nodes[parent]
            .children
            .iter()
            .take_while(|&&it| it != child)
            .any(|&before| self.starts_new_line(before, layout))
    }

    fn leaf_indent(&self, leaf: usize, layout: &mut Layout) -> IndentData {
        let node = self.leaves[leaf];
        let start = self.nodes[node].range.start();
        match self.nodes[node].parent {
            Some(parent) => self.child_offset(parent, node, Some(start), layout),
            None => self.indent_value(node, Some(start)),
        }
    }

    /// The indent of `child` relative to the line start, IntelliJ's
    /// `AbstractBlockWrapper.getChildOffset`.
    fn child_offset(
        &self,
        parent: usize,
        child: usize,
        target_start: Option<TextSize>,
        layout: &mut Layout,
    ) -> IndentData {
        let child_node = &self.nodes[child];
        let parent_node = &self.nodes[parent];
        let child_starts_new_line = self.starts_new_line(child, layout);
        let child_indent = if child_starts_new_line
            || !self.starts_new_line(parent, layout)
                && child_node.indent.is_relative()
                && self.indent_already_used_before(parent, child, layout)
        {
            self.indent_value(child, target_start)
        } else if child_node.indent.enforce_indent_to_children && !child_starts_new_line {
            if let Some(alignment) = child_node.alignment {
                let anchor = layout.alignment_anchors[alignment].unwrap_or_else(|| {
                    parent_node
                        .children
                        .iter()
                        .copied()
                        .find(|&it| {
                            let it_start = self.nodes[it].range.start();
                            it_start != parent_node.range.start()
                                && target_start.is_some_and(|target| it_start < target)
                        })
                        .unwrap_or(parent)
                });
                return self.symbols_before(anchor, layout);
            }
            let indent = self.indent_value(child, Some(parent_node.range.start()));
            if child_node.indent.enforce_children_relative_to_me {
                return indent + self.symbols_before(child, layout);
            }
            indent
        } else {
            IndentData::default()
        };

        if child_starts_new_line {
            if child_node.indent.absolute {
                let start = parent_node.range.start();
                let mut current = Some(parent);
                while let Some(node) =
                    current.filter(|&node| self.nodes[node].range.start() == start)
                {
                    layout.can_use_first_child_indent[node] = false;
                    current = self.nodes[node].parent;
                }
                return child_indent;
            }
            if child_node.indent.relative_to_direct_parent
                && child_node.range.start() > parent_node.range.start()
            {
                return child_indent + self.symbols_before(parent, layout);
            }
        }

        if child_node.range.start() == parent_node.range.start() {
            layout.can_use_first_child_indent[parent] = layout.can_use_first_child_indent[parent]
                && layout.can_use_first_child_indent[child]
                && child_indent.is_empty();
        }

        let grand_parent = parent_node.parent;
        if Some(parent_node.range.start()) == target_start || !self.starts_new_line(parent, layout)
        {
            return match grand_parent {
                Some(grand_parent) => {
                    child_indent + self.child_offset(grand_parent, parent, target_start, layout)
                }
                None => child_indent,
            };
        }
        let Some(grand_parent) = grand_parent else {
            return child_indent + self.white_space_indent(parent, layout);
        };
        if parent_node.indent.absolute {
            return match self.nodes[grand_parent].parent {
                Some(great_grand_parent) => {
                    child_indent
                        + self.child_offset(great_grand_parent, grand_parent, target_start, layout)
                }
                None => child_indent + self.white_space_indent(parent, layout),
            };
        }
        if layout.can_use_first_child_indent[parent] {
            child_indent + self.white_space_indent(parent, layout)
        } else {
            child_indent + self.child_offset(grand_parent, parent, target_start, layout)
        }
    }

    /// The innermost alignment of the blocks starting at `leaf`.
    fn leaf_alignment(&self, leaf: usize) -> Option<usize> {
        self.nodes_starting_at(leaf)
            .find_map(|node| self.nodes[node].alignment)
    }

    /// The column the blocks of `alignment` are aligned to, if a block with it is laid out.
    fn alignment_column(&self, alignment: usize, layout: &Layout) -> Option<i32> {
        let anchor = layout.alignment_anchors[alignment]?;
        layout
            .start_columns
            .get(self.nodes[anchor].first_leaf)
            .copied()
    }

    /// The indent of a leaf starting a line: the column of the previous block with the same
    /// alignment if there is one, otherwise `indent`.
    fn aligned_line_indent(
        &self,
        leaf: usize,
        indent: IndentData,
        layout: &Layout,
        decisions: &Decisions,
    ) -> IndentData {
        let Some(alignment) = self.leaf_alignment(leaf) else {
            return indent;
        };
        match layout.alignment_anchors[alignment] {
            Some(anchor) => self.symbols_before(anchor, layout),
            None => {
                let min_column = decisions.alignment_min_columns[alignment];
                if indent.total() < min_column {
                    IndentData::new(indent.indent_spaces, min_column - indent.indent_spaces)
                } else {
                    indent
                }
            }
        }
    }

    /// The text of the multi-line leaf block `leaf` with the indent of its lines after the first
    /// one shifted as much as its whitespace changes from `old_white_space` to `new_white_space`,
    /// if that changes the text. IntelliJ's `FormatProcessorUtils.replaceWhiteSpace` with
    /// `DocumentBasedFormattingModel.shiftIndentInside`.
    fn shift_indent_inside(
        &self,
        leaf: usize,
        old_white_space: &str,
        new_white_space: &str,
    ) -> Option<String> {
        let node = self.leaves[leaf];
        let text = &self.text[self.nodes[node].range];
        if !self.block(node).is_leaf() || !text.contains('\n') {
            return None;
        }
        let options = &self.settings.indent_options;
        let tab_size = options.tab_size as i32;
        let last_line_indent = |white_space: &str| {
            let last_line = white_space.rsplit('\n').next().unwrap_or_default();
            let spaces = last_line.chars().filter(|&c| c == ' ').count() as i32;
            let tabs = last_line.chars().filter(|&c| c == '\t').count() as i32;
            (spaces, tabs)
        };
        let (old_spaces, old_tabs) = last_line_indent(old_white_space);
        let (new_spaces, new_tabs) = last_line_indent(new_white_space);
        if (old_spaces, old_tabs) == (new_spaces, new_tabs) {
            return None;
        }
        let shift = new_spaces + new_tabs * tab_size - old_spaces - old_tabs * tab_size;

        let push_white_space = |result: &mut String, width: i32| {
            if width < 0 {
                return;
            }
            if options.use_tab_character && tab_size > 0 {
                result.extend(std::iter::repeat_n('\t', (width / tab_size) as usize));
                result.extend(std::iter::repeat_n(' ', (width % tab_size) as usize));
            } else {
                result.extend(std::iter::repeat_n(' ', width as usize));
            }
        };
        let mut result = String::with_capacity(text.len());
        let mut after_white_space = String::new();
        let mut white_space_width = 0;
        let mut inside_white_space = true;
        let mut line = 0;
        for c in text.chars() {
            match c {
                '\n' => {
                    let width = if line > 0 {
                        white_space_width + shift
                    } else {
                        white_space_width
                    };
                    push_white_space(&mut result, width);
                    result.push_str(&after_white_space);
                    inside_white_space = true;
                    white_space_width = 0;
                    after_white_space.clear();
                    result.push(c);
                    line += 1;
                }
                ' ' if inside_white_space => white_space_width += 1,
                '\t' if inside_white_space => white_space_width += tab_size,
                _ => {
                    if c != ' ' && c != '\t' {
                        inside_white_space = false;
                    }
                    after_white_space.push(c);
                }
            }
        }
        if line > 0 && !after_white_space.is_empty() {
            push_white_space(&mut result, white_space_width + shift);
            result.push_str(&after_white_space);
        }
        (result != text).then_some(result)
    }

    /// The new text of a gap, IntelliJ's `WhiteSpace.generateWhiteSpace`.
    fn generate_white_space(&self, ws: &WhiteSpace) -> String {
        let mut result = String::new();
        if ws.line_feeds > 0 {
            result.extend(std::iter::repeat_n('\n', ws.line_feeds as usize));
            let options = &self.settings.indent_options;
            if options.use_tab_character {
                let tab_size = options.tab_size.max(1) as i32;
                result.extend(std::iter::repeat_n(
                    '\t',
                    (ws.indent_spaces / tab_size) as usize,
                ));
                let rest = ws.indent_spaces % tab_size + ws.spaces;
                result.extend(std::iter::repeat_n(' ', rest.max(0) as usize));
            } else {
                result.extend(std::iter::repeat_n(' ', ws.total_spaces().max(0) as usize));
            }
        } else {
            result.extend(std::iter::repeat_n(' ', ws.total_spaces().max(0) as usize));
        }
        result
    }

    /// The indent of a new line inserted at `offset`, IntelliJ's `FormatProcessor.getIndentAt`.
    pub fn indent_for_new_line_at(&self, offset: TextSize) -> IndentData {
        let mut layout = self.layout(None, &Decisions::new(self)).0;
        let Some(last_leaf) = self.leaves.len().checked_sub(1) else {
            return IndentData::default();
        };
        let current = (0..self.leaves.len())
            .find(|&leaf| self.leaf_range(leaf).start() >= offset)
            .unwrap_or(last_leaf);
        let parent = match self.leaf_parent_for(offset, current) {
            Some(parent) => parent,
            None => {
                let previous = current
                    .checked_sub(1)
                    .and_then(|previous| self.leaf_parent_for(offset, previous));
                match previous {
                    Some(parent) => parent,
                    None => return IndentData::default(),
                }
            }
        };
        let index = self.new_child_position(parent, offset);
        let Some((parent, attributes, index)) = self.child_attributes_info(parent, index) else {
            return IndentData::default();
        };
        if let Some(alignment) = &attributes.alignment {
            let anchor = self
                .alignment_keys
                .iter()
                .position(|&key| key == alignment.key())
                .and_then(|alignment| layout.alignment_anchors[alignment])
                .filter(|&anchor| self.nodes[anchor].range.start() < offset);
            if let Some(anchor) = anchor {
                return self.symbols_before(anchor, &layout);
            }
        }
        self.calculate_child_offset(parent, attributes.child_indent, index, &mut layout)
    }

    /// The innermost block around `offset` a new child is added to, IntelliJ's
    /// `FormatProcessor.getParentFor` for a leaf.
    fn leaf_parent_for(&self, offset: TextSize, leaf: usize) -> Option<usize> {
        match self.previous_incomplete_block(leaf, offset) {
            Some(previous) => Some(self.last_nested_composite_for_same_range(previous)),
            None => std::iter::successors(Some(self.leaves[leaf]), |&node| self.nodes[node].parent)
                .find(|&node| {
                    let range = self.nodes[node].range;
                    range.start() < offset && range.end() >= offset
                }),
        }
    }

    /// The incomplete block before `offset` a new child continues, if any.
    fn previous_incomplete_block(&self, leaf: usize, offset: TextSize) -> Option<usize> {
        let mut current = self.leaves[leaf];
        while let Some(parent) = self.nodes[current]
            .parent
            .filter(|&parent| self.nodes[parent].range.start() > offset)
        {
            current = parent;
        }
        self.nodes[current].parent?;
        if self.nodes[current].range.end() <= offset {
            while !self.block(current).is_incomplete()
                && let Some(parent) = self.nodes[current]
                    .parent
                    .filter(|&parent| self.nodes[parent].range.end() <= offset)
            {
                current = parent;
            }
            if self.block(current).is_incomplete() {
                return Some(current);
            }
        }
        let parent = self.nodes[current].parent?;
        let siblings = &self.nodes[parent].children;
        let index = siblings.iter().position(|&it| it == current)?;
        let mut result = siblings[index.checked_sub(1)?];
        if !self.block(result).is_incomplete() {
            return None;
        }
        while let Some(last) = self.last_child_of(result)
            && self.block(last).is_incomplete()
        {
            result = last;
        }
        Some(result)
    }

    fn last_child_of(&self, node: usize) -> Option<usize> {
        let node = self.last_nested_composite_for_same_range(node);
        self.nodes[node].children.last().copied()
    }

    /// The innermost composite block sharing the range of `node` through single children.
    fn last_nested_composite_for_same_range(&self, node: usize) -> usize {
        let range = self.nodes[node].range;
        let mut result = node;
        while let [child] = self.nodes[result].children[..]
            && self.nodes[child].range == range
            && !self.nodes[child].children.is_empty()
        {
            result = child;
        }
        result
    }

    /// The index a child inserted at `offset` gets among the children of `parent`.
    fn new_child_position(&self, parent: usize, offset: TextSize) -> usize {
        let children = &self.nodes[self.last_nested_composite_for_same_range(parent)].children;
        children
            .iter()
            .position(|&child| self.nodes[child].range.start() >= offset)
            .unwrap_or(children.len())
    }

    /// Resolves the delegation of [`ChildAttributes`] to the previous or next child, IntelliJ's
    /// `FormatProcessor.getChildAttributesInfo`.
    fn child_attributes_info(
        &self,
        mut node: usize,
        mut index: usize,
    ) -> Option<(usize, ChildAttributes, usize)> {
        loop {
            let attributes = self.child_attributes(node, index);
            let children = &self.nodes[node].children;
            match attributes.delegate {
                Some(ChildAttributesDelegate::PrevChild) => {
                    node = if children.is_empty() {
                        self.leaves[self.nodes[node].first_leaf.checked_sub(1)?]
                    } else {
                        *children.get(index.checked_sub(1)?)?
                    };
                    index = self.nodes[node].children.len();
                }
                Some(ChildAttributesDelegate::NextChild) => {
                    node = if children.is_empty() {
                        *self.leaves.get(self.nodes[node].last_leaf + 1)?
                    } else {
                        *children.get(index)?
                    };
                    index = 0;
                }
                None => return Some((node, attributes, index)),
            }
        }
    }

    /// The indent of a new child of `parent` at `index`, IntelliJ's
    /// `AbstractBlockWrapper.calculateChildOffset`.
    fn calculate_child_offset(
        &self,
        parent: usize,
        child_indent: Option<Indent>,
        index: usize,
        layout: &mut Layout,
    ) -> IndentData {
        let options = &self.settings.indent_options;
        let child_indent = child_indent.unwrap_or(Indent::continuation_without_first());
        let indent = match child_indent.kind {
            IndentKind::Continuation => IndentData::new(options.continuation_indent_size as i32, 0),
            IndentKind::ContinuationWithoutFirst if index != 0 => {
                IndentData::new(options.continuation_indent_size as i32, 0)
            }
            IndentKind::ContinuationWithoutFirst | IndentKind::None => IndentData::default(),
            IndentKind::Label => IndentData::new(options.label_indent_size, 0),
            IndentKind::Spaces(spaces) => IndentData::new(spaces, 0),
            IndentKind::OutdentNormal => IndentData::new(-(options.indent_size as i32), 0),
            IndentKind::OutdentSpaces(spaces) => IndentData::new(0, -spaces),
            IndentKind::Normal => IndentData::new(options.indent_size as i32, 0),
        };
        if child_indent.relative_to_direct_parent {
            let column = layout.start_columns[self.nodes[parent].first_leaf];
            return IndentData::new(indent.indent_spaces + column, indent.spaces);
        }
        match self.nodes[parent].parent {
            Some(grand_parent)
                if !(layout.can_use_first_child_indent[parent]
                    && self.starts_new_line(parent, layout)) =>
            {
                indent + self.child_offset(grand_parent, parent, None, layout)
            }
            _ => indent + self.white_space_indent(parent, layout),
        }
    }

    fn child_attributes(&self, node: usize, index: usize) -> ChildAttributes {
        match &self.nodes[node].block {
            Some(block) => block.child_attributes(index),
            None => ChildAttributes::new(Some(Indent::none()), None),
        }
    }
}

/// `WhiteSpace.arrangeSpaces`; spaces are only set in whitespace that initially had some if the
/// spacing keeps the first column.
fn arrange_spaces(ws: &mut WhiteSpace, spacing: &Spacing, had_spaces: bool) {
    if spacing.keep_first_column && !had_spaces {
        return;
    }
    if ws.line_feeds == 0 {
        if spacing.min_spaces >= 0 && ws.total_spaces() < spacing.min_spaces {
            ws.indent_spaces = 0;
            ws.spaces = spacing.min_spaces;
        }
        if spacing.max_spaces >= 0 && ws.total_spaces() > spacing.max_spaces {
            ws.indent_spaces = 0;
            ws.spaces = spacing.max_spaces;
        }
    }
}

/// Formats the whitespace between the leaves of `root`, the block tree of `text`.
pub fn format_file(root: &dyn Block, text: &str, settings: &CommonCodeStyleSettings) -> TextEdit {
    FormattingModel::new(root, text, settings).format(&[])
}

/// Formats only the whitespace touching `ranges`; the rest of the text keeps its layout.
pub fn format_ranges(
    root: &dyn Block,
    text: &str,
    ranges: &[TextRange],
    settings: &CommonCodeStyleSettings,
) -> TextEdit {
    if ranges.is_empty() {
        return TextEdit::default();
    }
    FormattingModel::new(root, text, settings).format(ranges)
}

/// Like [`format_ranges`], also shifting the lines inside multi-line leaf blocks such as block
/// comments along with their first line, IntelliJ's formatting through a
/// `DocumentBasedFormattingModel`.
pub fn format_document_ranges(
    root: &dyn Block,
    text: &str,
    ranges: &[TextRange],
    settings: &CommonCodeStyleSettings,
) -> TextEdit {
    if ranges.is_empty() {
        return TextEdit::default();
    }
    FormattingModel::new(root, text, settings).format_document(ranges)
}
