//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/FlattenUseStatementsIntention.kt

use rover_base::bundle::RsBundle;
use rover_base::text::TextSize;
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::AnyRsAttr;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsUseGroup, RsUseSpeck};
use rover_syntax::red::{SyntaxElement, SyntaxNode, SyntaxToken};

use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;

/// Splits a group of a use item into separate paths:
/// `use a::{b, c};` becomes `use a::b; use a::c;`.
#[derive(Debug, Clone, Copy, Default)]
pub struct FlattenUseStatementsIntention;

#[derive(Debug, Clone)]
pub enum FlattenUseStatementsIntentionContext {
    PathInNestedGroup(PathInNestedGroup),
    PathInGroup(FlattenUseStatementsIntentionPathInGroup),
}

impl FlattenUseStatementsIntentionContext {
    pub fn use_specks(&self) -> &[PsiNode<RsUseSpeck>] {
        match self {
            FlattenUseStatementsIntentionContext::PathInNestedGroup(it) => &it.use_specks,
            FlattenUseStatementsIntentionContext::PathInGroup(it) => &it.use_specks,
        }
    }

    /// The node the flattened paths are inserted into.
    pub fn root(&self) -> &SyntaxNode {
        match self {
            FlattenUseStatementsIntentionContext::PathInNestedGroup(it) => &it.root,
            FlattenUseStatementsIntentionContext::PathInGroup(it) => &it.root,
        }
    }

    /// The node the flattened paths are inserted before.
    pub fn first_old_element(&self) -> &SyntaxNode {
        match self {
            FlattenUseStatementsIntentionContext::PathInNestedGroup(it) => &it.first_old_element,
            FlattenUseStatementsIntentionContext::PathInGroup(it) => &it.first_old_element,
        }
    }

    /// The elements to create for the flattened `paths`.
    pub fn create_elements(&self, db: &RoverDb, paths: &[String]) -> Vec<SyntaxNode> {
        match self {
            FlattenUseStatementsIntentionContext::PathInNestedGroup(it) => {
                it.create_elements(db, paths)
            }
            FlattenUseStatementsIntentionContext::PathInGroup(it) => it.create_elements(db, paths),
        }
    }

    /// The elements replaced by the flattened paths.
    pub fn old_elements(&self) -> &[SyntaxElement] {
        match self {
            FlattenUseStatementsIntentionContext::PathInNestedGroup(it) => &it.old_elements,
            FlattenUseStatementsIntentionContext::PathInGroup(it) => &it.old_elements,
        }
    }

    /// Where the caret goes relative to the start of the first flattened path.
    pub fn cursor_offset(&self) -> TextSize {
        match self {
            FlattenUseStatementsIntentionContext::PathInNestedGroup(it) => it.cursor_offset,
            FlattenUseStatementsIntentionContext::PathInGroup(it) => it.cursor_offset,
        }
    }

    pub fn base_path(&self) -> &str {
        match self {
            FlattenUseStatementsIntentionContext::PathInNestedGroup(it) => &it.base_path,
            FlattenUseStatementsIntentionContext::PathInGroup(it) => &it.base_path,
        }
    }
}

impl RsElementBaseIntentionAction for FlattenUseStatementsIntention {
    type Ctx = FlattenUseStatementsIntentionContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.flatten.use.statements", &[])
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
    ) -> Option<FlattenUseStatementsIntentionContext> {
        todo!()
    }

    fn invoke(
        &self,
        ctx: &mut ActionContext<'_>,
        applicable: FlattenUseStatementsIntentionContext,
    ) {
        todo!()
    }
}

impl FlattenUseStatementsIntention {
    fn make_separated_path(
        db: &RoverDb,
        base_path: &str,
        use_specks: &[PsiNode<RsUseSpeck>],
    ) -> Vec<String> {
        todo!()
    }

    fn add_base_path(local_path: &str, base_path: &str) -> String {
        match local_path {
            "self" => base_path.to_owned(),
            _ => format!("{base_path}::{local_path}"),
        }
    }
}

/// A group nested in another group: `use a::{b::{c, d}, e};`. The nested group is replaced by
/// one use speck per path.
#[derive(Debug, Clone)]
pub struct PathInNestedGroup {
    pub use_specks: Vec<PsiNode<RsUseSpeck>>,
    pub base_path: String,
    pub first_old_element: SyntaxNode,
    pub old_elements: Vec<SyntaxElement>,
    pub root: SyntaxNode,
    pub cursor_offset: TextSize,
}

impl PathInNestedGroup {
    /// `None` if `use_group` is not inside a use speck of another group.
    pub fn new(
        db: &RoverDb,
        use_group: &PsiNode<RsUseGroup>,
        use_specks: Vec<PsiNode<RsUseSpeck>>,
        base_path: String,
    ) -> Option<PathInNestedGroup> {
        todo!()
    }

    pub fn create_elements(&self, db: &RoverDb, paths: &[String]) -> Vec<SyntaxNode> {
        todo!()
    }
}

/// The top-level group of a use item: `use a::{b, c};`. The use item is replaced by one use
/// item per path, keeping its visibility and attributes.
#[derive(Debug, Clone)]
pub struct FlattenUseStatementsIntentionPathInGroup {
    pub use_specks: Vec<PsiNode<RsUseSpeck>>,
    pub base_path: String,
    pub first_old_element: SyntaxNode,
    attrs: Vec<AnyRsAttr>,
    visibility: Option<String>,
    pub old_elements: Vec<SyntaxElement>,
    pub root: SyntaxNode,
    pub cursor_offset: TextSize,
}

impl FlattenUseStatementsIntentionPathInGroup {
    /// `None` if `use_group` is not the group of a use item.
    pub fn new(
        db: &RoverDb,
        use_group: &PsiNode<RsUseGroup>,
        use_specks: Vec<PsiNode<RsUseSpeck>>,
        base_path: String,
    ) -> Option<FlattenUseStatementsIntentionPathInGroup> {
        todo!()
    }

    pub fn create_elements(&self, db: &RoverDb, paths: &[String]) -> Vec<SyntaxNode> {
        todo!()
    }
}
