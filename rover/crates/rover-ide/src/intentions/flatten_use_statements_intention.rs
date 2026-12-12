//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/FlattenUseStatementsIntention.kt

use rover_base::bundle::RsBundle;
use rover_base::text::TextSize;
use rover_core::psi::element::{PsiElement, PsiNode};
use rover_core::psi::ext::{AnyRsAttr, RsAttr, RsUseGroupExt};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::ast_traits::{AstNode, support};
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsUseGroup, RsUseItem, RsUseSpeck, RsVis};
use rover_syntax::red::{Direction, SyntaxElement, SyntaxNode, SyntaxToken};
use rover_syntax::syntax_editor::SyntaxEditor;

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

    /// The text between two consecutive flattened paths.
    fn separator(&self) -> String {
        match self {
            FlattenUseStatementsIntentionContext::PathInNestedGroup(it) => {
                if line_prefix(&it.first_old_element)
                    .chars()
                    .all(char::is_whitespace)
                {
                    line_break(&it.first_old_element)
                } else {
                    " ".to_owned()
                }
            }
            FlattenUseStatementsIntentionContext::PathInGroup(it) => {
                line_break(&it.first_old_element)
            }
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
        _editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<FlattenUseStatementsIntentionContext> {
        let use_group_on_cursor = element.parent_ancestors().find_map(RsUseGroup::cast)?;
        let is_nested = use_group_on_cursor
            .syntax()
            .ancestors()
            .skip(1)
            .any(|ancestor| RsUseGroup::can_cast(ancestor.kind()));
        let sibling_use_speck = |direction| {
            element
                .siblings_with_tokens(direction)
                .skip(1)
                .find_map(|sibling| RsUseSpeck::cast(sibling.into_node()?))
        };
        let use_speck_on_cursor = sibling_use_speck(Direction::Prev)
            .or_else(|| sibling_use_speck(Direction::Next))
            .or_else(|| element.parent_ancestors().find_map(RsUseSpeck::cast))?;

        let use_group = PsiNode::new(use_group_on_cursor);
        let use_speck_on_cursor = PsiNode::new(use_speck_on_cursor);
        let base_path = use_group.parent_use_speck(db).path(db)?.text(db);
        let mut use_speck_list = use_speck_siblings(&use_speck_on_cursor, Direction::Prev);
        use_speck_list.push(use_speck_on_cursor.clone());
        use_speck_list.extend(use_speck_siblings(&use_speck_on_cursor, Direction::Next));
        if use_speck_list.len() == 1 {
            return None;
        }

        if is_nested {
            PathInNestedGroup::new(db, &use_group, use_speck_list, base_path)
                .map(FlattenUseStatementsIntentionContext::PathInNestedGroup)
        } else {
            FlattenUseStatementsIntentionPathInGroup::new(db, &use_group, use_speck_list, base_path)
                .map(FlattenUseStatementsIntentionContext::PathInGroup)
        }
    }

    fn invoke(
        &self,
        ctx: &mut ActionContext<'_>,
        applicable: FlattenUseStatementsIntentionContext,
    ) {
        let db = ctx.db;
        let paths = Self::make_separated_path(db, applicable.base_path(), applicable.use_specks());
        let created = applicable.create_elements(db, &paths);
        if created.is_empty() {
            return;
        }

        let factory = RsPsiFactory::new();
        let separator = applicable.separator();
        let mut elements: Vec<SyntaxElement> = Vec::with_capacity(created.len() * 2 - 1);
        for (index, node) in created.into_iter().enumerate() {
            if index > 0 {
                elements.push(factory.create_whitespace(&separator).into());
            }
            elements.push(node.into());
        }

        let first_old_element = applicable.first_old_element().clone();
        let start = first_old_element.text_range().start();
        let first_old_element = SyntaxElement::from(first_old_element);
        let mut editor = SyntaxEditor::new(applicable.root().clone());
        for old_element in applicable.old_elements() {
            if *old_element != first_old_element {
                editor.delete(old_element.clone());
            }
        }
        editor.replace_with_many(first_old_element, elements);

        if let Err(error) = ctx.add_syntax_edit(editor).and_then(|()| ctx.commit()) {
            tracing::error!("cannot flatten use statements: {error}");
            return;
        }
        if let Some(editor) = ctx.editor() {
            editor.move_caret_to_offset(start + applicable.cursor_offset());
        }
    }
}

/// The use specks next to `use_speck` in its group in `direction`, nearest first.
fn use_speck_siblings(
    use_speck: &PsiNode<RsUseSpeck>,
    direction: Direction,
) -> Vec<PsiNode<RsUseSpeck>> {
    use_speck
        .as_ast()
        .map(|use_speck| {
            use_speck
                .syntax()
                .siblings(direction)
                .skip(1)
                .filter_map(RsUseSpeck::cast)
                .map(PsiNode::new)
                .collect()
        })
        .unwrap_or_default()
}

/// The text of the line of `node` before `node`.
fn line_prefix(node: &SyntaxNode) -> String {
    let mut pieces = Vec::new();
    let mut token = node.first_token().and_then(|token| token.prev_token());
    while let Some(current) = token {
        let text = current.text();
        if let Some(newline) = text.rfind('\n') {
            pieces.push(text[newline + 1..].to_owned());
            break;
        }
        pieces.push(text.to_owned());
        token = current.prev_token();
    }
    pieces
        .iter()
        .rev()
        .flat_map(|piece| piece.chars())
        .collect()
}

/// A line break followed by the indentation of the line of `node`.
fn line_break(node: &SyntaxNode) -> String {
    let indent: String = line_prefix(node)
        .chars()
        .take_while(|c| c.is_whitespace())
        .collect();
    format!("\n{indent}")
}

/// The texts of the meta items of `attrs`.
fn meta_item_texts(db: &RoverDb, attrs: &[AnyRsAttr]) -> Vec<String> {
    attrs
        .iter()
        .filter_map(|attr| Some(attr.meta_item(db)?.text(db)))
        .collect()
}

/// Applies `edit` to the detached tree `node` belongs to and returns the edited node of type `T`.
fn edit_detached<T: AstNode>(node: &T, edit: impl FnOnce(&mut SyntaxEditor)) -> SyntaxNode {
    let mut editor = SyntaxEditor::new(node.syntax().clone());
    edit(&mut editor);
    match editor.finish() {
        Ok(result) => result
            .new_root
            .descendants()
            .find_map(T::cast)
            .map_or_else(|| node.syntax().clone(), |edited| edited.syntax().clone()),
        Err(error) => {
            tracing::error!("invalid syntax edit: {error}");
            node.syntax().clone()
        }
    }
}

impl FlattenUseStatementsIntention {
    fn make_separated_path(
        db: &RoverDb,
        base_path: &str,
        use_specks: &[PsiNode<RsUseSpeck>],
    ) -> Vec<String> {
        use_specks
            .iter()
            .flat_map(|use_speck| {
                let use_speck_list = use_speck
                    .use_group(db)
                    .map(|use_group| use_group.use_speck_list(db));
                match (use_speck_list, use_speck.path(db)) {
                    (Some(use_speck_list), Some(path)) => Self::make_separated_path(
                        db,
                        &format!("{base_path}::{}", path.text(db)),
                        &use_speck_list,
                    ),
                    _ => vec![Self::add_base_path(&use_speck.text(db), base_path)],
                }
            })
            .collect()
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
        let first_old_element = use_group.syntax(db).parent()?;
        let root = first_old_element
            .parent()
            .filter(|root| RsUseGroup::can_cast(root.kind()))?;
        let old_elements = [first_old_element.clone().into()]
            .into_iter()
            .chain(
                first_old_element
                    .next_sibling_or_token()
                    .filter(|next| next.kind() == SyntaxKind::COMMA.raw()),
            )
            .collect();
        Some(PathInNestedGroup {
            use_specks,
            base_path,
            first_old_element,
            old_elements,
            root,
            cursor_offset: TextSize::ZERO,
        })
    }

    pub fn create_elements(&self, _db: &RoverDb, paths: &[String]) -> Vec<SyntaxNode> {
        let factory = RsPsiFactory::new();
        paths
            .iter()
            .map(|path| {
                let use_speck = factory.create_use_speck(path);
                edit_detached(&use_speck, |editor| {
                    editor.append_child(use_speck.syntax(), factory.create_comma());
                })
            })
            .collect()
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
        let first_old_element = use_group.syntax(db).parent()?.parent()?;
        let use_item = RsUseItem::cast(first_old_element.clone())?;
        let root = first_old_element.parent()?;
        let visibility = support::child::<RsVis>(use_item.syntax()).map(|vis| vis.syntax().text());
        let attrs = PsiNode::new(use_item).descendants_of_type::<AnyRsAttr>(db);

        let line_break = line_break(&first_old_element);
        let mut prefix = String::new();
        for meta_item in meta_item_texts(db, &attrs) {
            prefix.push_str(&format!("#[{meta_item}]{line_break}"));
        }
        if let Some(visibility) = &visibility {
            prefix.push_str(visibility);
            prefix.push(' ');
        }
        prefix.push_str("use ");

        Some(FlattenUseStatementsIntentionPathInGroup {
            use_specks,
            base_path,
            old_elements: vec![first_old_element.clone().into()],
            first_old_element,
            attrs,
            visibility,
            root,
            cursor_offset: TextSize::of(&prefix),
        })
    }

    pub fn create_elements(&self, db: &RoverDb, paths: &[String]) -> Vec<SyntaxNode> {
        let factory = RsPsiFactory::new();
        let line_break = line_break(&self.first_old_element);
        let meta_items = meta_item_texts(db, &self.attrs);
        // A visibility modifier or attributes are invalid inside a use group, so they are
        // restored on each use item.
        paths
            .iter()
            .map(|path| {
                let item =
                    factory.create_use_item(path, self.visibility.as_deref().unwrap_or(""), None);
                let Some(first) = item.syntax().first_child_or_token() else {
                    return item.syntax().clone();
                };
                if meta_items.is_empty() {
                    return item.syntax().clone();
                }
                edit_detached(&item, |editor| {
                    let mut attrs = Vec::with_capacity(meta_items.len() * 2);
                    for meta_item in &meta_items {
                        attrs.push(factory.create_outer_attr(meta_item).syntax().clone().into());
                        attrs.push(factory.create_whitespace(&line_break).into());
                    }
                    editor.insert_all_before(first, attrs);
                })
            })
            .collect()
    }
}
