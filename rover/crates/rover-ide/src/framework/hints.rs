//! Results of the presentation features: inlay hints, code vision, parameter info, folding,
//! structure view, line markers, highlighting, navigation and find usages.

use std::fmt;

use rover_base::colors::RsColor;
use rover_base::icons::{IconKind, RsIcon};
use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_syntax::ptr::NodeKey;
use smol_str::SmolStr;

/// An offset in a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FilePosition {
    pub file_id: FileId,
    pub offset: TextSize,
}

/// A range of a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FileRange {
    pub file_id: FileId,
    pub range: TextRange,
}

/// Where navigation leads, IntelliJ's `NavigationItem` with its presentation.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NavigationTarget {
    pub file_id: FileId,
    /// The range of the whole target element.
    pub full_range: TextRange,
    /// The range to place the caret at, usually the name of the element.
    pub focus_range: Option<TextRange>,
    pub name: SmolStr,
    pub kind: Option<IconKind>,
    pub container_name: Option<SmolStr>,
    pub description: Option<String>,
    pub element: Option<NodeKey>,
}

impl NavigationTarget {
    pub fn new(
        file_id: FileId,
        full_range: TextRange,
        name: impl Into<SmolStr>,
    ) -> NavigationTarget {
        NavigationTarget {
            file_id,
            full_range,
            focus_range: None,
            name: name.into(),
            kind: None,
            container_name: None,
            description: None,
            element: None,
        }
    }

    /// The offset navigation moves the caret to.
    pub fn navigation_offset(&self) -> TextSize {
        self.focus_range.unwrap_or(self.full_range).start()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InlayHintKind {
    Type,
    Parameter,
    Chaining,
    Other,
}

/// The content of an inlay hint, a tree of IntelliJ's `InlayPresentation`s.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InlayHintPresentation {
    Text(String),
    Sequence(Vec<InlayHintPresentation>),
    /// Shown collapsed until clicked, IntelliJ's `CollapsiblePresentation`.
    Collapsible {
        collapsed: Box<InlayHintPresentation>,
        expanded: Box<InlayHintPresentation>,
        starts_collapsed: bool,
    },
    /// Clicking navigates to `target`.
    Navigable {
        target: Box<NavigationTarget>,
        inner: Box<InlayHintPresentation>,
    },
    WithTooltip {
        tooltip: String,
        inner: Box<InlayHintPresentation>,
    },
}

impl InlayHintPresentation {
    pub fn text(text: impl Into<String>) -> InlayHintPresentation {
        InlayHintPresentation::Text(text.into())
    }

    /// Joins presentations, flattening nested sequences and dropping empty texts.
    pub fn seq(parts: impl IntoIterator<Item = InlayHintPresentation>) -> InlayHintPresentation {
        let mut flat = Vec::new();
        for part in parts {
            match part {
                InlayHintPresentation::Sequence(inner) => flat.extend(inner),
                InlayHintPresentation::Text(text) if text.is_empty() => {}
                part => flat.push(part),
            }
        }
        if flat.len() == 1 {
            flat.pop().unwrap()
        } else {
            InlayHintPresentation::Sequence(flat)
        }
    }

    /// The text shown initially: collapsible parts in their initial state.
    pub fn render(&self) -> String {
        let mut text = String::new();
        self.render_into(&mut text, None);
        text
    }

    /// The text with every collapsible part expanded.
    pub fn render_expanded(&self) -> String {
        let mut text = String::new();
        self.render_into(&mut text, Some(false));
        text
    }

    fn render_into(&self, out: &mut String, collapsed: Option<bool>) {
        match self {
            InlayHintPresentation::Text(text) => out.push_str(text),
            InlayHintPresentation::Sequence(parts) => {
                for part in parts {
                    part.render_into(out, collapsed);
                }
            }
            InlayHintPresentation::Collapsible {
                collapsed: short,
                expanded,
                starts_collapsed,
            } => {
                if collapsed.unwrap_or(*starts_collapsed) {
                    short.render_into(out, collapsed);
                } else {
                    expanded.render_into(out, collapsed);
                }
            }
            InlayHintPresentation::Navigable { inner, .. }
            | InlayHintPresentation::WithTooltip { inner, .. } => inner.render_into(out, collapsed),
        }
    }
}

impl fmt::Display for InlayHintPresentation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.render())
    }
}

/// A piece of information shown inline in the code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InlayHint {
    pub offset: TextSize,
    pub kind: InlayHintKind,
    pub presentation: InlayHintPresentation,
    pub padding_left: bool,
    pub padding_right: bool,
    /// Whether the hint belongs to the text before it rather than after it.
    pub relates_to_preceding_text: bool,
}

/// An annotation shown above a declaration, e.g. the number of usages or implementations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeVisionEntry {
    pub range: TextRange,
    pub text: String,
    pub tooltip: Option<String>,
    pub icon: Option<RsIcon>,
    pub targets: Vec<NavigationTarget>,
}

/// One signature of a call shown by parameter info.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParameterInfoItem {
    pub text: String,
    /// The range of the current parameter in `text`.
    pub highlight_range: Option<TextRange>,
    /// Signatures that do not match the arguments are shown disabled.
    pub disabled: bool,
}

/// The signatures of the call at the caret, IntelliJ's parameter info popup.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParameterInfo {
    pub items: Vec<ParameterInfoItem>,
    pub current_parameter: Option<usize>,
}

/// A foldable region, IntelliJ's `FoldingDescriptor`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FoldingDescriptor {
    pub range: TextRange,
    pub placeholder_text: String,
    pub collapsed_by_default: bool,
    pub element: Option<NodeKey>,
}

/// A node of the structure view of a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StructureViewElement {
    pub presentable_text: String,
    pub location_string: Option<String>,
    pub icon: Option<RsIcon>,
    pub range: TextRange,
    pub navigation_offset: TextSize,
    pub is_public: bool,
    pub children: Vec<StructureViewElement>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GutterIconAlignment {
    Left,
    Center,
    Right,
}

/// A gutter icon, IntelliJ's `LineMarkerInfo`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineMarkerInfo {
    /// The range of the element the marker belongs to; the marker is shown on its first line.
    pub range: TextRange,
    pub icon: RsIcon,
    pub tooltip: Option<String>,
    pub alignment: GutterIconAlignment,
    /// Where clicking the icon navigates to.
    pub targets: Vec<NavigationTarget>,
}

/// A range highlighted with a semantic color.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct HighlightRange {
    pub range: TextRange,
    pub color: RsColor,
}

/// The kind of a usage in find usages results, IntelliJ's `UsageType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct UsageType(&'static str);

impl UsageType {
    pub const UNCLASSIFIED: UsageType = UsageType("Unclassified");
    pub const READ: UsageType = UsageType("Value read");
    pub const WRITE: UsageType = UsageType("Value write");
    pub const COMMENT_USAGE: UsageType = UsageType("Usage in comments");
    pub const LITERAL_USAGE: UsageType = UsageType("Usage in string constants");

    pub const fn new(name: &'static str) -> UsageType {
        UsageType(name)
    }

    pub fn name(self) -> &'static str {
        self.0
    }
}

impl fmt::Display for UsageType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

/// How a usage accesses a variable, IntelliJ's `ReadWriteAccessDetector.Access`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReadWriteAccess {
    Read,
    Write,
    ReadWrite,
}

impl ReadWriteAccess {
    pub fn is_read(self) -> bool {
        matches!(self, ReadWriteAccess::Read | ReadWriteAccess::ReadWrite)
    }

    pub fn is_write(self) -> bool {
        matches!(self, ReadWriteAccess::Write | ReadWriteAccess::ReadWrite)
    }
}

/// A usage found by find usages, IntelliJ's `UsageInfo`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct UsageInfo {
    pub file_id: FileId,
    pub range: TextRange,
    pub element: Option<NodeKey>,
    pub usage_type: Option<UsageType>,
    pub access: Option<ReadWriteAccess>,
    /// Usages in comments and string literals.
    pub is_non_code_usage: bool,
}

impl UsageInfo {
    pub fn new(file_id: FileId, range: TextRange) -> UsageInfo {
        UsageInfo {
            file_id,
            range,
            element: None,
            usage_type: None,
            access: None,
            is_non_code_usage: false,
        }
    }
}
