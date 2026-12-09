//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/RemoveMetaItemFix.kt

use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::psi::ext::{RsElementExt, RsMetaItemRsMetaItemPsiOrStubExt};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsMetaItem, RsMetaItemArgs};
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::fixes::remove_element_fix::RemoveElementFix;
use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Removes a feature from a `feature` attribute, or the whole attribute if it is the only one.
#[derive(Debug, Clone)]
pub struct RemoveMetaItemFix {
    base: RemoveElementFix,
}

impl RemoveMetaItemFix {
    pub fn new(db: &RoverDb, meta_item: &PsiNode<RsMetaItem>) -> RemoveMetaItemFix {
        let name = match meta_item.name(db) {
            Some(name) => format!("feature `{name}`"),
            None => "feature".to_owned(),
        };
        let element = SyntaxElement::Node(meta_item.syntax(db));
        RemoveMetaItemFix {
            base: RemoveElementFix::new(element, name),
        }
    }
}

impl RsQuickFixBase for RemoveMetaItemFix {
    type Element = SyntaxElement;

    fn element(&self) -> &SyntaxElement {
        self.base.element()
    }

    fn family_name(&self) -> String {
        self.base.family_name()
    }

    fn text(&self) -> String {
        self.base.text()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &SyntaxElement) {
        let db = ctx.db;
        let Some(item) = element
            .as_node()
            .filter(|it| RsMetaItem::can_cast(it.kind()))
        else {
            return;
        };
        let Some(arguments) = item.parent().and_then(RsMetaItemArgs::cast) else {
            return;
        };
        let mut editor = SyntaxEditor::new(item.clone());
        match arguments.meta_item_list().count() {
            0 => return,
            1 => {
                let attr = arguments
                    .syntax()
                    .parent()
                    .and_then(|it| it.parent())
                    .filter(|it| {
                        matches!(
                            SyntaxKind::from_raw(it.kind()),
                            Some(SyntaxKind::INNER_ATTR | SyntaxKind::OUTER_ATTR)
                        )
                    });
                let Some(attr) = attr else {
                    return;
                };
                delete_with_whitespace(&mut editor, attr);
            }
            _ => PsiNode::new(RsNode::from(item.clone()))
                .delete_with_surrounding_comma_and_whitespace(db, &mut editor),
        }
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot remove meta item: {error}");
        }
    }
}

/// Deletes `node` together with the whitespace before it, or after it if it is the first
/// element of its parent.
fn delete_with_whitespace(editor: &mut SyntaxEditor, node: SyntaxNode) {
    let node = SyntaxElement::from(node);
    let is_whitespace = |it: &SyntaxElement| it.kind() == SyntaxKind::WHITE_SPACE.raw();
    match node.prev_sibling_or_token() {
        Some(prev) if is_whitespace(&prev) => editor.delete(prev),
        None => {
            if let Some(next) = node.next_sibling_or_token().filter(is_whitespace) {
                editor.delete(next);
            }
        }
        Some(_) => {}
    }
    editor.delete(node);
}
