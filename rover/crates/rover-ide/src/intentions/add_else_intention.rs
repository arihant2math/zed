//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/AddElseIntention.kt

use rover_base::bundle::RsBundle;
use rover_base::ids::FileId;
use rover_base::text::TextSize;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsExpr, RsIfExpr};
use rover_syntax::red::{SyntaxElement, SyntaxToken};
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::framework::EditorExt;
use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;
use crate::utils::PsiInsertionPlace;

#[derive(Debug, Clone, Copy, Default)]
pub struct AddElseIntention;

impl RsElementBaseIntentionAction for AddElseIntention {
    type Ctx = PsiInsertionPlace;

    fn text(&self) -> String {
        RsBundle::message("intention.name.add.else.branch.to.this.if.statement", &[])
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
    ) -> Option<PsiInsertionPlace> {
        let if_expr = element.parent_ancestors().find_map(RsIfExpr::cast)?;
        if if_expr.else_branch().is_some() {
            return None;
        }
        let block = if_expr.block()?;
        let rbrace = block.rbrace()?;
        let lbrace = block.lbrace()?;
        if element.text_range().start() >= lbrace.text_range().end() && *element != rbrace {
            return None;
        }
        PsiInsertionPlace::after(db, &SyntaxElement::Node(block.syntax().clone()))
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: PsiInsertionPlace) {
        let db = ctx.db;
        let factory = RsPsiFactory::new();
        let RsExpr::IfExpr(new_if_expr) = factory.create_expression("if a {} else {}") else {
            return;
        };
        let Some(else_branch) = new_if_expr.else_branch() else {
            return;
        };
        let Some(else_block) = else_branch.block() else {
            return;
        };
        let else_text = else_branch.syntax().text();
        let block_offset_in_else =
            else_block.syntax().text_range().start() - else_branch.syntax().text_range().start();

        let mut editor = SyntaxEditor::new(applicable.root());
        let Some(file_id) = editor.root().file_id() else {
            return;
        };
        applicable.insert_multiple(
            &mut editor,
            vec![
                factory.create_whitespace(" ").into(),
                else_branch.syntax().clone().into(),
            ],
        );
        let edit = match editor.finish() {
            Ok(edit) => edit.text_edit,
            Err(error) => {
                tracing::error!("cannot add an else branch: {error}");
                return;
            }
        };
        let Some(else_offset) = (&edit).into_iter().find_map(|indel| {
            let position = indel.insert.find(&else_text)?;
            Some(indel.delete.start() + TextSize::new(u32::try_from(position).ok()?))
        }) else {
            return;
        };
        let result = ctx
            .transaction
            .add_file_edit(file_id, edit)
            .map_err(Into::into)
            .and_then(|()| ctx.commit());
        if let Err(error) = result {
            tracing::error!("cannot add an else branch: {error}");
            return;
        }

        let caret_offset = else_offset + block_offset_in_else + TextSize::new(1);
        let Some(context) = element_at(db, file_id, caret_offset) else {
            return;
        };
        if let Some(editor) = ctx.editor() {
            editor.move_caret_to_offset_with_context(db, &context, caret_offset);
        }
    }
}

fn element_at(db: &RoverDb, file_id: FileId, offset: TextSize) -> Option<PsiNode<RsNode>> {
    let token = db
        .rust_syntax(file_id)?
        .token_at_offset(offset)
        .right_biased()?;
    Some(PsiNode::new(RsNode::from(token.parent()?)))
}
