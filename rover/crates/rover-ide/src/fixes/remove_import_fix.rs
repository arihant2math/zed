//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/RemoveImportFix.kt

use rover_base::bundle::RsBundle;
use rover_base::ids::FileId;
use rover_base::text::TextSize;
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{RsElementExt, RsUseGroupExt};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsUseGroup, RsUseItem, RsUseSpeck};
use rover_syntax::syntax_editor::SyntaxEditor;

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
    element.delete_with_surrounding_comma_and_whitespace(db, &mut editor);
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
