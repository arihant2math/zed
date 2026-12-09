//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/NestUseStatementsIntention.kt

use rover_base::bundle::RsBundle;
use rover_base::text::TextSize;
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsPath, RsUseGroup, RsUseItem, RsUseSpeck};
use rover_syntax::red::{SyntaxElement, SyntaxNode, SyntaxToken};

use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;

/// Merges use items or use specks sharing the first path segment into a group:
/// `use a::b; use a::c;` becomes `use a::{b, c};`.
#[derive(Debug, Clone, Copy, Default)]
pub struct NestUseStatementsIntention;

#[derive(Debug, Clone)]
pub enum NestUseStatementsIntentionContext {
    PathInUseItem(PathInUseItem),
    PathInGroup(NestUseStatementsIntentionPathInGroup),
}

impl NestUseStatementsIntentionContext {
    pub fn use_specks(&self) -> &[PsiNode<RsUseSpeck>] {
        match self {
            NestUseStatementsIntentionContext::PathInUseItem(it) => &it.use_specks,
            NestUseStatementsIntentionContext::PathInGroup(it) => &it.use_specks,
        }
    }

    /// The node the grouped path is inserted into.
    pub fn root(&self) -> &SyntaxNode {
        match self {
            NestUseStatementsIntentionContext::PathInUseItem(it) => &it.root,
            NestUseStatementsIntentionContext::PathInGroup(it) => &it.root,
        }
    }

    /// The node the grouped path is inserted after.
    pub fn first_old_element(&self) -> &SyntaxNode {
        match self {
            NestUseStatementsIntentionContext::PathInUseItem(it) => &it.first_old_element,
            NestUseStatementsIntentionContext::PathInGroup(it) => &it.first_old_element,
        }
    }

    /// The element to create for the grouped `path`.
    pub fn create_element(&self, db: &RoverDb, path: &str) -> SyntaxNode {
        match self {
            NestUseStatementsIntentionContext::PathInUseItem(it) => it.create_element(db, path),
            NestUseStatementsIntentionContext::PathInGroup(it) => it.create_element(db, path),
        }
    }

    /// The elements replaced by the grouped path.
    pub fn old_elements(&self) -> &[SyntaxElement] {
        match self {
            NestUseStatementsIntentionContext::PathInUseItem(it) => &it.old_elements,
            NestUseStatementsIntentionContext::PathInGroup(it) => &it.old_elements,
        }
    }

    /// Where the caret goes relative to the start of the grouped path.
    pub fn cursor_offset(&self) -> TextSize {
        match self {
            NestUseStatementsIntentionContext::PathInUseItem(it) => it.cursor_offset,
            NestUseStatementsIntentionContext::PathInGroup(it) => it.cursor_offset,
        }
    }

    pub fn base_path(&self) -> &str {
        match self {
            NestUseStatementsIntentionContext::PathInUseItem(it) => &it.base_path,
            NestUseStatementsIntentionContext::PathInGroup(it) => &it.base_path,
        }
    }
}

impl RsElementBaseIntentionAction for NestUseStatementsIntention {
    type Ctx = NestUseStatementsIntentionContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.nest.use.statements", &[])
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn attribute_macro_handling_strategy(&self) -> InvokeInside {
        InvokeInside::MacroCall
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<NestUseStatementsIntentionContext> {
        todo!()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: NestUseStatementsIntentionContext) {
        todo!()
    }
}

impl NestUseStatementsIntention {
    /// `base_path::{...}` with the given use specks relative to `base_path`.
    fn make_grouped_path(
        db: &RoverDb,
        base_path: &str,
        use_specks: &[PsiNode<RsUseSpeck>],
    ) -> String {
        todo!()
    }

    fn delete_base_path(full_path: &str, base_path: &str) -> String {
        if full_path == base_path {
            "self".to_owned()
        } else if full_path.starts_with(base_path) {
            let prefix = format!("{base_path}::");
            full_path
                .strip_prefix(&prefix)
                .unwrap_or(full_path)
                .to_owned()
        } else {
            full_path.to_owned()
        }
    }
}

/// Sibling use items with the same first path segment and visibility.
#[derive(Debug, Clone)]
pub struct PathInUseItem {
    use_item: PsiNode<RsUseItem>,
    pub base_path: String,
    pub use_specks: Vec<PsiNode<RsUseSpeck>>,
    pub old_elements: Vec<SyntaxElement>,
    pub first_old_element: SyntaxNode,
    pub root: SyntaxNode,
    pub cursor_offset: TextSize,
}

impl PathInUseItem {
    /// `None` if no sibling of `use_item_on_cursor` can be merged with it.
    pub fn create(
        db: &RoverDb,
        use_item_on_cursor: &PsiNode<RsUseItem>,
        use_speck: &PsiNode<RsUseSpeck>,
    ) -> Option<PathInUseItem> {
        todo!()
    }

    pub fn create_element(&self, db: &RoverDb, path: &str) -> SyntaxNode {
        todo!()
    }
}

/// Use specks of the same group with the same first path segment.
#[derive(Debug, Clone)]
pub struct NestUseStatementsIntentionPathInGroup {
    pub use_specks: Vec<PsiNode<RsUseSpeck>>,
    pub base_path: String,
    pub old_elements: Vec<SyntaxElement>,
    pub first_old_element: SyntaxNode,
    pub root: SyntaxNode,
    pub cursor_offset: TextSize,
}

impl NestUseStatementsIntentionPathInGroup {
    /// `None` if no other use speck of `use_group` can be merged with `use_speck_on_cursor`.
    pub fn create(
        db: &RoverDb,
        use_group: &PsiNode<RsUseGroup>,
        use_speck_on_cursor: &PsiNode<RsUseSpeck>,
    ) -> Option<NestUseStatementsIntentionPathInGroup> {
        todo!()
    }

    pub fn create_element(&self, db: &RoverDb, path: &str) -> SyntaxNode {
        todo!()
    }
}

/// The first segment of `path`, with a leading `::` if the path has one.
pub fn get_base_path_from_path(db: &RoverDb, path: &PsiNode<RsPath>) -> String {
    todo!()
}
