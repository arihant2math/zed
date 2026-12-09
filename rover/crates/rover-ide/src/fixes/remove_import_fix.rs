//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/RemoveImportFix.kt

use rover_base::bundle::RsBundle;
use rover_base::ids::FileId;
use rover_base::text::TextSize;
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{
    PsiElementExt, PsiElementSyntaxElementExt, RsElementExt, RsUseGroupExt,
};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsUseGroup, RsUseItem, RsUseSpeck};
use rover_syntax::red::SyntaxElement;
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::token_type::RS_COMMENTS;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;
use crate::intentions::remove_curly_braces_intention::RemoveCurlyBracesIntention;

/// Removes a use speck or a whole use item.
#[derive(Debug, Clone)]
pub struct RemoveImportFix {
    element: PsiNode<RsNode>,
}

impl RemoveImportFix {
    pub fn new(element: PsiNode<RsNode>) -> RemoveImportFix {
        RemoveImportFix { element }
    }
}

impl RsQuickFixBase for RemoveImportFix {
    type Element = PsiNode<RsNode>;

    fn element(&self) -> &PsiNode<RsNode> {
        &self.element
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.remove.unused.import", &[])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsNode>) {
        let Some(element) = AnyRsElement::from_psi_node(element.clone()) else {
            return;
        };
        delete_use_speck_or_use_item(ctx, &element);
    }
}

/// Deletes `element`, a use speck or a use item. A group left empty is deleted with its use
/// speck; a group left with a single speck loses its braces.
fn delete_use_speck_or_use_item(ctx: &mut ActionContext<'_>, element: &AnyRsElement) {
    let db = ctx.db;
    let group_start = element
        .parent(db)
        .and_then(|parent| parent.cast::<RsUseGroup>())
        .map(|group| group.syntax(db).text_range().start());

    let mut editor = SyntaxEditor::new(element.syntax(db));
    delete_with_surrounding_trivia(db, element, &mut editor);
    if let Err(error) = ctx.add_syntax_edit(editor) {
        tracing::error!("cannot remove import: {error}");
        return;
    }

    let (Some(group_start), Some(file_id)) = (group_start, element.psi().file_id()) else {
        return;
    };
    if let Err(error) = ctx.commit() {
        tracing::error!("cannot remove import: {error}");
        return;
    }
    let Some(group) = find_use_group(db, file_id, group_start) else {
        return;
    };
    let parent_speck = group.parent_use_speck(db);
    if group.syntax_node(db).use_speck_list().next().is_none() {
        delete_use_speck(ctx, &parent_speck);
    } else {
        let Some(applicable) =
            RemoveCurlyBracesIntention::create_context_if_compatible(db, &parent_speck)
        else {
            return;
        };
        RemoveCurlyBracesIntention::remove_curly_braces_from_use_speck(ctx, &applicable);
    }
}

/// Deletes `element` with the comments and whitespace around it and a surrounding comma. The
/// whitespace that separates the neighbours of the element is left in place, as the formatter
/// would restore it, and the whitespace after the comma of the first speck of a group is dropped.
fn delete_with_surrounding_trivia(db: &RoverDb, element: &AnyRsElement, editor: &mut SyntaxEditor) {
    let right: Vec<SyntaxElement> = element
        .right_siblings(db)
        .take_while(is_whitespace_or_comment)
        .collect();
    let mut left: Vec<SyntaxElement> = element
        .left_siblings(db)
        .take_while(is_whitespace_or_comment)
        .collect();
    left.reverse();

    let node = SyntaxElement::from(element.syntax(db));
    let in_group = node
        .parent()
        .is_some_and(|parent| parent.kind() == SyntaxKind::USE_GROUP.raw());
    let is_first = left
        .first()
        .map_or(node.prev_sibling_or_token(), |first| {
            first.prev_sibling_or_token()
        })
        .is_none_or(|prev| prev.kind() == SyntaxKind::LBRACE.raw());

    let mut kept_whitespace = None;
    if !in_group {
        let has_next = right
            .last()
            .map_or(node.next_sibling_or_token(), |last| {
                last.next_sibling_or_token()
            })
            .is_some();
        let mut kept = if has_next { left.iter() } else { right.iter() };
        kept_whitespace = kept
            .find(|it| it.kind() == SyntaxKind::WHITE_SPACE.raw())
            .cloned();
    }
    for trivia in right.into_iter().chain(left) {
        if Some(&trivia) != kept_whitespace.as_ref() {
            editor.delete(trivia);
        }
    }

    if in_group
        && is_first
        && let Some(comma) = node.get_next_non_comment_sibling()
        && comma.kind() == SyntaxKind::COMMA.raw()
        && let Some(whitespace) = comma.next_sibling_or_token()
        && whitespace.kind() == SyntaxKind::WHITE_SPACE.raw()
    {
        editor.delete(whitespace);
    }
    element.delete_with_surrounding_comma(db, editor);
}

fn is_whitespace_or_comment(element: &SyntaxElement) -> bool {
    element.kind() == SyntaxKind::WHITE_SPACE.raw() || RS_COMMENTS.contains(element.kind())
}

/// The use group starting at `offset` of the current text of `file_id`.
fn find_use_group(db: &RoverDb, file_id: FileId, offset: TextSize) -> Option<PsiNode<RsUseGroup>> {
    let root = db.rust_syntax(file_id)?;
    let token = root.token_at_offset(offset).right_biased()?;
    let group = RsUseGroup::cast(token.parent()?)?;
    (group.syntax().text_range().start() == offset).then(|| PsiNode::new(group))
}

/// Deletes `use_speck`, or its use item if it is the root speck.
pub fn delete_use_speck(ctx: &mut ActionContext<'_>, use_speck: &PsiNode<RsUseSpeck>) {
    let element = match use_speck
        .parent(ctx.db)
        .and_then(|parent| parent.cast::<RsUseItem>())
    {
        Some(use_item) => AnyRsElement::UseItem(use_item),
        None => AnyRsElement::UseSpeck(use_speck.clone()),
    };
    delete_use_speck_or_use_item(ctx, &element);
}
