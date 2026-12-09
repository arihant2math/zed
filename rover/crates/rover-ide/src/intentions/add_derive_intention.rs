//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/AddDeriveIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{FromPsiNode, PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{
    AnyRsStructOrEnumItemElement, RsDocAndAttributeOwnerRsOuterAttributeOwnerExt,
    RsStructOrEnumItemElementExt,
};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsOuterAttr;
use rover_syntax::red::{SyntaxElement, SyntaxToken};
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::framework::EditorExt;
use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;

#[derive(Debug, Clone, Copy, Default)]
pub struct AddDeriveIntention;

#[derive(Debug, Clone)]
pub struct AddDeriveIntentionContext {
    pub item: AnyRsStructOrEnumItemElement,
    pub item_start: SyntaxToken,
}

impl RsElementBaseIntentionAction for AddDeriveIntention {
    type Ctx = AddDeriveIntentionContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.add.derive.clause", &[])
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.name.add.derive.clause", &[])
    }

    fn attribute_macro_handling_strategy(&self) -> InvokeInside {
        InvokeInside::MacroCall
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        _editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<AddDeriveIntentionContext> {
        let item = element.parent_ancestors().find_map(|node| {
            AnyRsStructOrEnumItemElement::from_psi_node(PsiNode::new(RsNode::from(node)))
        })?;
        let keyword = match item.first_keyword(db)? {
            SyntaxElement::Token(token) => token,
            SyntaxElement::Node(node) => node.first_token()?,
        };
        Some(AddDeriveIntentionContext {
            item,
            item_start: keyword,
        })
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: AddDeriveIntentionContext) {
        let Some(derive_attr) =
            Self::find_or_create_derive_attr(ctx, &applicable.item, &applicable.item_start)
        else {
            return;
        };
        Self::move_caret(ctx, &derive_attr);
    }
}

impl AddDeriveIntention {
    fn find_or_create_derive_attr(
        ctx: &mut ActionContext<'_>,
        item: &AnyRsStructOrEnumItemElement,
        keyword: &SyntaxToken,
    ) -> Option<PsiNode<RsOuterAttr>> {
        let db = ctx.db;
        if let Some(existing_derive_attr) = item.find_outer_attr(db, "derive") {
            return Some(existing_derive_attr);
        }

        let item_node = item.syntax(db);
        let anchor = std::iter::successors(Some(SyntaxElement::Token(keyword.clone())), |it| {
            it.parent().map(SyntaxElement::Node)
        })
        .find(|it| it.parent().as_ref() == Some(&item_node))?;
        let attr_offset = anchor.text_range().start();

        let factory = RsPsiFactory::new();
        let attr = factory.create_outer_attr("derive()");
        let mut editor = SyntaxEditor::new(item_node.clone());
        let file_id = editor.root().file_id()?;
        editor.insert_all_before(
            anchor.clone(),
            vec![
                attr.syntax().clone().into(),
                factory
                    .create_whitespace(&format!("\n{}", indent_before(&anchor)))
                    .into(),
            ],
        );
        if let Err(error) = ctx.add_syntax_edit(editor).and_then(|()| ctx.commit()) {
            tracing::error!("cannot add a derive attribute: {error}");
            return None;
        }

        db.rust_syntax(file_id)?
            .token_at_offset(attr_offset)
            .right_biased()?
            .parent_ancestors()
            .find_map(RsOuterAttr::cast)
            .map(PsiNode::new)
    }

    fn move_caret(ctx: &mut ActionContext<'_>, derive_attr: &PsiNode<RsOuterAttr>) {
        let db = ctx.db;
        let attr = derive_attr.syntax_node(db);
        let rparen = attr
            .meta_item()
            .and_then(|meta| meta.meta_item_args())
            .and_then(|args| args.rparen());
        let Some(offset) = rparen
            .or_else(|| attr.rbrack())
            .map(|token| token.text_range().start())
        else {
            return;
        };
        if let Some(editor) = ctx.editor() {
            editor.move_caret_to_offset_with_context(db, derive_attr, offset);
        }
    }
}

/// The indentation of the line `element` starts at, if it follows the indentation directly.
fn indent_before(element: &SyntaxElement) -> String {
    let first_token = match element {
        SyntaxElement::Token(token) => Some(token.clone()),
        SyntaxElement::Node(node) => node.first_token(),
    };
    let Some(whitespace) = first_token
        .and_then(|token| token.prev_token())
        .filter(|token| token.kind() == SyntaxKind::WHITE_SPACE.raw())
    else {
        return String::new();
    };
    whitespace
        .text()
        .rsplit_once('\n')
        .map(|(_, indent)| indent.to_owned())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use rover_base::text::TextSize;
    use rover_base::vfs::VfsPath;
    use rover_db::Change;

    use super::*;
    use crate::framework::action::{IntentionAction, find_applicable_intention};

    fn apply(before: &str) -> String {
        let (head, tail) = before.split_once("<caret>").unwrap();
        let db = RoverDb::new();
        let path = VfsPath::new_memory("/main.rs");
        db.apply_change(
            Change::new()
                .set_file_text(path.clone(), format!("{head}{tail}"))
                .clone(),
        )
        .unwrap();
        let file_id = db.vfs().file_id(&path).unwrap();
        let root = db.rust_syntax(file_id).unwrap();
        let mut editor = Editor::for_file(&db, file_id).unwrap();
        editor.move_caret_to_offset(TextSize::of(head));
        let intention: &dyn IntentionAction = &AddDeriveIntention;
        let applicable = find_applicable_intention(&db, &editor, &root, intention).unwrap();
        let mut ctx = ActionContext::new(&db).with_editor(&mut editor);
        intention.invoke(&mut ctx, applicable);
        let caret = ctx.editor().unwrap().caret_offset();
        let mut result = editor.text().to_owned();
        result.insert_str(usize::from(caret), "<caret>");
        result
    }

    #[test]
    fn adds_derive_before_struct() {
        assert_eq!(
            apply("struct Test<caret> {}"),
            "#[derive(<caret>)]\nstruct Test {}"
        );
    }

    #[test]
    fn adds_derive_before_visibility() {
        assert_eq!(
            apply("pub struct Test<caret> {}"),
            "#[derive(<caret>)]\npub struct Test {}"
        );
    }

    #[test]
    fn adds_derive_before_enum() {
        assert_eq!(
            apply("enum Test <caret>{\n    Something\n}"),
            "#[derive(<caret>)]\nenum Test {\n    Something\n}"
        );
    }

    #[test]
    fn keeps_indentation() {
        assert_eq!(
            apply("mod m {\n    pub(crate) struct Test<caret>;\n}"),
            "mod m {\n    #[derive(<caret>)]\n    pub(crate) struct Test;\n}"
        );
    }

    #[test]
    fn reuses_existing_derive() {
        assert_eq!(
            apply("#[derive(Something)]\nstruct Test<caret> {}"),
            "#[derive(Something<caret>)]\nstruct Test {}"
        );
    }
}
