//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/UnwrapSingleExprIntention.kt

use rover_base::bundle::RsBundle;
use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::{RsBlockExprExt, RsBlockExt, RsStmtRsExprStmtExt};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::types::extensions::ExtensionsRsExprExt;
use rover_db::RoverDb;
use rover_db::edit::PsiTransactionError;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsBlockExpr, RsExpr, RsExprStmt, RsMatchArm};
use rover_syntax::red::{SyntaxElement, SyntaxToken};
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::formatter::settings::RsCodeStyleSettings;
use crate::formatter::{CodeStyleSettings, RsFormattingModelBuilder};
use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::framework::{CommonCodeStyleSettings, format_ranges};
use crate::intentions::RsElementBaseIntentionAction;
use crate::utils::PsiModificationUtil;

/// Removes the braces around a block consisting of a single expression or a single statement
/// of type `()`.
#[derive(Debug, Clone, Copy, Default)]
pub struct UnwrapSingleExprIntention;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct UnwrapSingleExprIntentionContext {
    pub block_expr: PsiNode<RsBlockExpr>,
    pub expr: PsiNode<RsExpr>,
    /// The text of the intention, which says whether an expression or a statement is unwrapped.
    pub text: String,
}

impl RsElementBaseIntentionAction for UnwrapSingleExprIntention {
    type Ctx = UnwrapSingleExprIntentionContext;

    fn text(&self) -> String {
        String::new()
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.name.remove.braces.from.single.expression", &[])
    }

    fn text_for(&self, ctx: &UnwrapSingleExprIntentionContext) -> String {
        ctx.text.clone()
    }

    fn attribute_macro_handling_strategy(&self) -> InvokeInside {
        InvokeInside::MacroCall
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        _editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<UnwrapSingleExprIntentionContext> {
        let block_expr = PsiNode::new(element.parent_ancestors().find_map(RsBlockExpr::cast)?);
        if block_expr.is_unsafe(db)
            || block_expr.is_async(db)
            || block_expr.is_try(db)
            || block_expr.is_const(db)
        {
            return None;
        }
        let block = PsiNode::new(block_expr.syntax_node(db).block()?);

        let single_statement = block.single_stmt(db)?.cast::<RsExprStmt>()?;
        if !PsiModificationUtil::can_replace(db, &SyntaxElement::Node(block_expr.syntax(db))) {
            return None;
        }
        let expr = single_statement.expr(db)?;
        let text = if single_statement.is_tail_stmt(db) {
            RsBundle::message("intention.name.remove.braces.from.single.expression", &[])
        } else if expr.type_(db).is_unit() {
            RsBundle::message(
                "intention.name.remove.braces.from.single.expression.statement",
                &[],
            )
        } else {
            return None;
        };
        Some(UnwrapSingleExprIntentionContext {
            block_expr,
            expr,
            text,
        })
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: UnwrapSingleExprIntentionContext) {
        let db = ctx.db;
        let block_syntax = applicable.block_expr.syntax(db);
        let mut editor = SyntaxEditor::new(block_syntax.clone());
        if let Some(arm) = block_syntax.parent().and_then(RsMatchArm::cast)
            && arm.comma().is_none()
        {
            editor.append_child(arm.syntax(), RsPsiFactory::new().create_comma());
        }

        let expr_range = applicable.expr.text_range();
        let relative_caret_position = ctx.editor().map(|editor| {
            editor
                .caret_offset()
                .raw()
                .saturating_sub(expr_range.start().raw())
                .min(expr_range.len().raw())
        });
        let start = applicable.block_expr.text_range().start();
        let inserted = TextRange::at(start, expr_range.len());
        let file_id = applicable.block_expr.file_id();

        editor.replace(block_syntax, applicable.expr.syntax(db));
        if let Err(error) = ctx.add_syntax_edit(editor).and_then(|()| ctx.commit()) {
            tracing::error!("cannot remove braces from the expression: {error}");
            return;
        }
        if let (Some(editor), Some(relative)) = (ctx.editor(), relative_caret_position) {
            editor.move_caret_to_offset(start + TextSize::new(relative));
        }
        if let Some(file_id) = file_id
            && let Err(error) = reformat(ctx, file_id, inserted)
        {
            tracing::error!("cannot reformat the unwrapped expression: {error}");
        }
    }
}

fn reformat(
    ctx: &mut ActionContext<'_>,
    file_id: FileId,
    range: TextRange,
) -> Result<(), PsiTransactionError> {
    let db = ctx.db;
    let (Some(root), Some(text)) = (db.rust_syntax(file_id), db.file_text(file_id)) else {
        return Ok(());
    };
    let settings = CodeStyleSettings::new(
        CommonCodeStyleSettings::default(),
        RsCodeStyleSettings::default(),
    );
    let model = RsFormattingModelBuilder.create_model(&root, &settings);
    let edit = format_ranges(&*model, &text, &[range], settings.common_settings());
    ctx.transaction.add_file_edit(file_id, edit)?;
    ctx.commit()
}
