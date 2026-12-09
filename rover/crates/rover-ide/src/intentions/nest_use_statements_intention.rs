//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/NestUseStatementsIntention.kt

use std::mem;

use rover_base::bundle::RsBundle;
use rover_base::text::{TextRange, TextSize};
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::{
    PsiElementExt, RsPathExt, RsReferenceElementBase, RsVisibilityOwner, RsVisible,
};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsPath, RsUseGroup, RsUseItem, RsUseSpeck};
use rover_syntax::red::{SyntaxElement, SyntaxNode, SyntaxToken};
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::token_type::RS_COMMENTS;

use crate::formatter::settings::RsCodeStyleSettings;
use crate::formatter::{CodeStyleSettings, RsFormattingModelBuilder};
use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::framework::{CommonCodeStyleSettings, format_ranges};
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
        _editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<NestUseStatementsIntentionContext> {
        let use_item_on_cursor = ancestor_strict::<RsUseItem>(element)?;
        let use_group_on_cursor = ancestor_strict::<RsUseGroup>(element);
        let use_speck_on_cursor = ancestor_strict::<RsUseSpeck>(element)?;

        match use_group_on_cursor {
            Some(use_group) => {
                NestUseStatementsIntentionPathInGroup::create(db, &use_group, &use_speck_on_cursor)
                    .map(NestUseStatementsIntentionContext::PathInGroup)
            }
            None => PathInUseItem::create(db, &use_item_on_cursor, &use_speck_on_cursor)
                .map(NestUseStatementsIntentionContext::PathInUseItem),
        }
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: NestUseStatementsIntentionContext) {
        let db = ctx.db;
        let root = applicable.root().clone();
        let Some(file_id) = root.file_id() else {
            return;
        };
        let path = Self::make_grouped_path(db, applicable.base_path(), applicable.use_specks());
        let factory = RsPsiFactory::new();

        let mut children = Children::new(&root);
        let inserted: SyntaxElement = applicable.create_element(db, &path).into();
        children.insert_after(
            &applicable.first_old_element().clone().into(),
            vec![inserted.clone()],
        );

        for prev_element in applicable.old_elements() {
            let existing_comment = prev_element
                .as_node()
                .and_then(SyntaxNode::first_child_or_token)
                .and_then(SyntaxElement::into_token)
                .filter(|token| RS_COMMENTS.contains(token.kind()));
            if let Some(comment) = existing_comment {
                children.insert_before(
                    &inserted,
                    vec![comment.into(), factory.create_newline().into()],
                );
            }
            children.delete(prev_element);
        }

        let next_use_speck_exists = children.after(&inserted).any(|element| {
            element
                .as_node()
                .is_some_and(|node| RsUseSpeck::can_cast(node.kind()))
        });
        if next_use_speck_exists {
            children.insert_after(&inserted, vec![factory.create_comma().into()]);
        }

        let inserted_start = children.offset_of(&inserted);
        let reformat_range = children.range_to_reformat();
        let mut editor = SyntaxEditor::new(root);
        children.apply(&mut editor);
        let edit = match editor.finish() {
            Ok(edit) => edit,
            Err(error) => {
                tracing::error!("cannot nest use statements: {error}");
                return;
            }
        };
        if let Err(error) = ctx
            .transaction
            .add_file_edit(file_id, edit.text_edit)
            .map_err(Into::into)
            .and_then(|()| ctx.commit())
        {
            tracing::error!("cannot nest use statements: {error}");
            return;
        }

        let caret = inserted_start + applicable.cursor_offset();
        let caret = reformat(ctx, file_id, reformat_range, caret).unwrap_or(caret);
        if let Some(editor) = ctx.editor()
            && editor.file_id() == file_id
        {
            editor.move_caret_to_offset(caret);
        }
    }
}

fn ancestor_strict<N: AstNode>(element: &SyntaxToken) -> Option<PsiNode<N>> {
    element
        .parent_ancestors()
        .find_map(N::cast)
        .map(PsiNode::new)
}

/// Reformats `range` of the file and returns where `offset` is afterwards.
fn reformat(
    ctx: &mut ActionContext<'_>,
    file_id: rover_base::ids::FileId,
    range: TextRange,
    offset: TextSize,
) -> Option<TextSize> {
    let db = ctx.db;
    let root = db.rust_syntax(file_id)?;
    let settings = CodeStyleSettings::new(
        CommonCodeStyleSettings::default(),
        RsCodeStyleSettings::default(),
    );
    let model = RsFormattingModelBuilder.create_model(&root, &settings);
    let edit = format_ranges(&*model, &root.text(), &[range], settings.common_settings());
    let caret = edit.apply_to_offset(offset);
    if let Err(error) = ctx
        .transaction
        .add_file_edit(file_id, edit)
        .map_err(Into::into)
        .and_then(|()| ctx.commit())
    {
        tracing::error!("cannot reformat nested use statements: {error}");
        return None;
    }
    caret
}

/// The children of the node the grouped path is inserted into, as they are while the intention
/// modifies them.
struct Children {
    root: SyntaxNode,
    start: TextSize,
    items: Vec<Child>,
    removed: Vec<SyntaxElement>,
}

enum Child {
    Existing(SyntaxElement),
    Added(SyntaxElement),
}

impl Child {
    fn element(&self) -> &SyntaxElement {
        match self {
            Child::Existing(element) | Child::Added(element) => element,
        }
    }

    fn is_whitespace(&self) -> bool {
        self.element().kind() == SyntaxKind::WHITE_SPACE.raw()
    }
}

impl Children {
    fn new(root: &SyntaxNode) -> Children {
        Children {
            root: root.clone(),
            start: root.text_range().start(),
            items: root.children_with_tokens().map(Child::Existing).collect(),
            removed: Vec::new(),
        }
    }

    fn position(&self, element: &SyntaxElement) -> Option<usize> {
        self.items.iter().position(|it| it.element() == element)
    }

    fn insert_at(&mut self, index: usize, elements: Vec<SyntaxElement>) {
        self.items
            .splice(index..index, elements.into_iter().map(Child::Added));
    }

    fn insert_after(&mut self, anchor: &SyntaxElement, elements: Vec<SyntaxElement>) {
        if let Some(index) = self.position(anchor) {
            self.insert_at(index + 1, elements);
        }
    }

    fn insert_before(&mut self, anchor: &SyntaxElement, elements: Vec<SyntaxElement>) {
        if let Some(index) = self.position(anchor) {
            self.insert_at(index, elements);
        }
    }

    /// Removes `element`. If it was between two whitespaces, the one before it is removed too.
    fn delete(&mut self, element: &SyntaxElement) {
        let Some(index) = self.position(element) else {
            return;
        };
        self.remove(index);
        if index > 0
            && index < self.items.len()
            && self.items[index - 1].is_whitespace()
            && self.items[index].is_whitespace()
        {
            self.remove(index - 1);
        }
    }

    fn remove(&mut self, index: usize) {
        if let Child::Existing(element) = self.items.remove(index) {
            self.removed.push(element);
        }
    }

    fn after<'a>(&'a self, element: &SyntaxElement) -> impl Iterator<Item = &'a SyntaxElement> {
        let start = self.position(element).map_or(self.items.len(), |it| it + 1);
        self.items[start..].iter().map(Child::element)
    }

    /// The start of `element` in the text the children make up.
    fn offset_of(&self, element: &SyntaxElement) -> TextSize {
        self.start_of(self.position(element).unwrap_or(self.items.len()))
    }

    fn start_of(&self, index: usize) -> TextSize {
        self.start
            + self.items[..index]
                .iter()
                .map(|it| it.element().text_range().len())
                .sum::<TextSize>()
    }

    /// The range of the added children and the whitespace in front of them.
    fn range_to_reformat(&self) -> TextRange {
        let is_added = |it: &Child| matches!(it, Child::Added(_));
        let Some(first) = self.items.iter().position(is_added) else {
            return TextRange::empty(self.start);
        };
        let last = self.items.iter().rposition(is_added).unwrap_or(first);
        let first = if first > 0 && self.items[first - 1].is_whitespace() {
            first - 1
        } else {
            first
        };
        let end = self.start_of(last) + self.items[last].element().text_range().len();
        TextRange::new(self.start_of(first), end)
    }

    fn apply(self, editor: &mut SyntaxEditor) {
        for element in self.removed {
            editor.delete(element);
        }
        let mut anchor: Option<SyntaxElement> = None;
        let mut run = Vec::new();
        for item in self.items {
            match item {
                Child::Added(element) => run.push(element),
                Child::Existing(element) => {
                    if !run.is_empty() {
                        let run = mem::take(&mut run);
                        match &anchor {
                            Some(anchor) => editor.insert_all_after(anchor.clone(), run),
                            None => editor.insert_all_before(element.clone(), run),
                        }
                    }
                    anchor = Some(element);
                }
            }
        }
        if !run.is_empty() {
            match anchor {
                Some(anchor) => editor.insert_all_after(anchor, run),
                None => {
                    for element in run {
                        editor.append_child(&self.root, element);
                    }
                }
            }
        }
    }
}

impl NestUseStatementsIntention {
    /// `base_path::{...}` with the given use specks relative to `base_path`.
    fn make_grouped_path(
        db: &RoverDb,
        base_path: &str,
        use_specks: &[PsiNode<RsUseSpeck>],
    ) -> String {
        let mut use_specks_in_group = Vec::new();
        for use_speck in use_specks {
            let path_is_base = use_speck
                .path(db)
                .is_some_and(|path| path.text(db) == base_path);
            if path_is_base {
                if let Some(use_group) = use_speck.use_group(db) {
                    use_specks_in_group.extend(
                        use_group
                            .use_speck_list(db)
                            .iter()
                            .map(|use_speck| use_speck.text(db)),
                    );
                    continue;
                }
                if let Some(alias) = use_speck.alias(db) {
                    use_specks_in_group.push(format!("self {}", alias.text(db)));
                    continue;
                }
            }
            use_specks_in_group.push(Self::delete_base_path(&use_speck.text(db), base_path));
        }
        format!("{base_path}::{{\n{}\n}}", use_specks_in_group.join(",\n"))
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
        let base_path = get_base_path_from_path(db, &use_speck.path(db)?);
        let visibility = use_item_on_cursor.visibility(db);
        let has_same_base_path = |use_item: &PsiNode<RsUseItem>| {
            let base_path_of_item = use_item
                .use_speck(db)
                .and_then(|use_speck| use_speck.path(db))
                .map(|path| get_base_path_from_path(db, &path));
            base_path_of_item.as_deref() == Some(base_path.as_str())
                && use_item.visibility(db) == visibility
        };
        let sibling_use_items = |siblings: Vec<SyntaxElement>| -> Vec<PsiNode<RsUseItem>> {
            siblings
                .into_iter()
                .filter_map(SyntaxElement::into_node)
                .filter_map(RsUseItem::cast)
                .map(PsiNode::new)
                .filter(|use_item| has_same_base_path(use_item))
                .collect()
        };

        let mut use_items = sibling_use_items(use_item_on_cursor.left_siblings(db).collect());
        use_items.push(use_item_on_cursor.clone());
        use_items.extend(sibling_use_items(
            use_item_on_cursor.right_siblings(db).collect(),
        ));
        if use_items.len() == 1 {
            return None;
        }

        let root = use_item_on_cursor.syntax(db).parent()?;
        Some(PathInUseItem {
            use_item: use_item_on_cursor.clone(),
            base_path,
            use_specks: use_items
                .iter()
                .filter_map(|use_item| use_item.use_speck(db))
                .collect(),
            old_elements: use_items
                .iter()
                .map(|use_item| use_item.syntax(db).into())
                .collect(),
            first_old_element: use_items.first()?.syntax(db),
            root,
            cursor_offset: TextSize::of("use "),
        })
    }

    pub fn create_element(&self, db: &RoverDb, path: &str) -> SyntaxNode {
        let vis = RsVisibilityOwner::vis(&self.use_item, db)
            .map(|vis| vis.text(db))
            .unwrap_or_default();
        RsPsiFactory::new()
            .create_use_item(path, &vis, None)
            .syntax()
            .clone()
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
        let base_path = get_base_path_from_path(db, &use_speck_on_cursor.path(db)?);
        let sibling_use_specks = |siblings: Vec<SyntaxElement>| -> Vec<PsiNode<RsUseSpeck>> {
            siblings
                .into_iter()
                .filter_map(SyntaxElement::into_node)
                .filter_map(RsUseSpeck::cast)
                .map(PsiNode::new)
                .filter(|use_speck| {
                    use_speck
                        .path(db)
                        .map(|path| get_base_path_from_path(db, &path))
                        .is_some_and(|path| path == base_path)
                })
                .collect()
        };

        let mut use_specks = sibling_use_specks(use_speck_on_cursor.left_siblings(db).collect());
        use_specks.push(use_speck_on_cursor.clone());
        use_specks.extend(sibling_use_specks(
            use_speck_on_cursor.right_siblings(db).collect(),
        ));
        if use_specks.len() == 1 {
            return None;
        }

        let mut old_elements = Vec::new();
        for use_speck in &use_specks {
            let syntax = use_speck.syntax(db);
            let next_comma = syntax
                .next_sibling_or_token()
                .filter(|next| next.kind() == SyntaxKind::COMMA.raw());
            old_elements.push(syntax.into());
            old_elements.extend(next_comma);
        }
        Some(NestUseStatementsIntentionPathInGroup {
            first_old_element: use_specks.first()?.syntax(db),
            root: use_group.syntax(db),
            use_specks,
            base_path,
            old_elements,
            cursor_offset: TextSize::new(0),
        })
    }

    pub fn create_element(&self, _db: &RoverDb, path: &str) -> SyntaxNode {
        RsPsiFactory::new().create_use_speck(path).syntax().clone()
    }
}

/// The first segment of `path`, with a leading `::` if the path has one.
pub fn get_base_path_from_path(db: &RoverDb, path: &PsiNode<RsPath>) -> String {
    let base_path = path.base_path(db);
    let name = RsReferenceElementBase::reference_name(&base_path, db).unwrap_or_default();
    if base_path.syntax_node(db).coloncolon().is_some() {
        format!("::{name}")
    } else {
        name.to_string()
    }
}

#[cfg(test)]
mod tests {
    use rover_base::ids::FileId;
    use rover_base::vfs::VfsPath;
    use rover_db::Change;
    use rover_syntax::parser::parse_file;

    use super::*;
    use crate::framework::action::{IntentionAction, find_applicable_intention};

    fn is_available(text: &str) -> bool {
        let caret = text.find("/*caret*/").unwrap();
        let text = text.replace("/*caret*/", "");
        let db = RoverDb::new();
        let path = VfsPath::new_memory("/main.rs");
        db.apply_change(Change::new().set_file_text(path.clone(), text).clone())
            .unwrap();
        let file_id = db.vfs().file_id(&path).unwrap();
        let mut editor = Editor::for_file(&db, file_id).unwrap();
        editor.move_caret_to_offset(TextSize::new(caret as u32));
        let root = db.rust_syntax(file_id).unwrap();
        let intention: &dyn IntentionAction = &NestUseStatementsIntention;
        find_applicable_intention(&db, &editor, &root, intention).is_some()
    }

    #[test]
    fn availability() {
        assert!(is_available("use /*caret*/std::error;\nuse std::io;"));
        assert!(is_available("use ::a1/*caret*/::b1::c;\nuse ::a1::b2::c;"));
        assert!(!is_available("use std::/*caret*/error;"));
        assert!(!is_available("use a1::/*caret*/b::c;\nuse a2::b::c;"));
        assert!(!is_available("use ::a1/*caret*/::b::c;\nuse a1::b::c;"));
    }

    #[test]
    fn deleting_between_whitespaces_removes_the_one_before() {
        let file = parse_file("use a;\nuse b;\nuse c;", FileId(0)).syntax_node();
        let mut children = Children::new(&file);
        let second = file.children().nth(1).unwrap().into();
        children.delete(&second);
        assert_eq!(
            children
                .items
                .iter()
                .map(|it| it.element().text())
                .collect::<Vec<_>>(),
            ["use a;", "\n", "use c;"]
        );
    }
}
