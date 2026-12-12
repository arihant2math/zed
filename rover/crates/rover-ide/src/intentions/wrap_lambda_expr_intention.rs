//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/WrapLambdaExprIntention.kt

use rover_base::bundle::RsBundle;
use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::RsBlockExt;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_db::edit::PsiTransactionError;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsBlockExpr, RsExpr, RsLambdaExpr};
use rover_syntax::red::{SyntaxElement, SyntaxToken};
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::formatter::settings::RsCodeStyleSettings;
use crate::formatter::{CodeStyleSettings, RsFormattingModelBuilder};
use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::framework::{CommonCodeStyleSettings, format_ranges};
use crate::intentions::RsElementBaseIntentionAction;
use crate::utils::PsiModificationUtil;

/// Wraps the body of a closure in braces.
#[derive(Debug, Clone, Copy, Default)]
pub struct WrapLambdaExprIntention;

impl RsElementBaseIntentionAction for WrapLambdaExprIntention {
    /// The body of the closure.
    type Ctx = PsiNode<RsExpr>;

    fn text(&self) -> String {
        RsBundle::message("intention.name.add.braces.to.lambda.expression", &[])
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
    ) -> Option<PsiNode<RsExpr>> {
        let lambda_expr = element.parent_ancestors().find_map(RsLambdaExpr::cast)?;
        let body = lambda_expr.expr()?;
        if matches!(body, RsExpr::BlockExpr(_)) {
            return None;
        }
        if !PsiModificationUtil::can_replace(db, &SyntaxElement::Node(body.syntax().clone())) {
            return None;
        }
        Some(PsiNode::new(body))
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: PsiNode<RsExpr>) {
        let db = ctx.db;
        let old = applicable.syntax(db);
        let start = old.text_range().start();
        let relative_caret_position = ctx
            .editor()
            .map(|editor| i64::from(editor.caret_offset().raw()) - i64::from(start.raw()));

        let body = format!("\n{}\n", applicable.text(db));
        let block_expr = RsPsiFactory::new().create_block_expr(&body);
        let range = TextRange::at(start, block_expr.syntax().text_range().len());
        let mut editor = SyntaxEditor::new(old.clone());
        editor.replace(old, block_expr.syntax().clone());
        if let Err(error) = ctx.add_syntax_edit(editor).and_then(|()| ctx.commit()) {
            tracing::error!("cannot add braces to the lambda expression: {error}");
            return;
        }
        let Some(file_id) = applicable.file_id() else {
            return;
        };

        if let Err(error) = reformat(ctx, file_id, range) {
            tracing::error!("cannot reformat the lambda body: {error}");
        }
        let tail_start = ctx
            .db
            .rust_syntax(file_id)
            .and_then(|root| root.token_at_offset(start).right_biased())
            .and_then(|token| token.parent_ancestors().find_map(RsBlockExpr::cast))
            .and_then(|block_expr| block_expr.block())
            .and_then(|block| PsiNode::new(block).syntax_tail_stmt(db))
            .map(|tail| tail.text_range().start());
        if let (Some(tail_start), Some(relative), Some(editor)) =
            (tail_start, relative_caret_position, ctx.editor())
            && let Ok(offset) = u32::try_from(i64::from(tail_start.raw()) + relative)
        {
            editor.move_caret_to_offset(TextSize::new(offset));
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
