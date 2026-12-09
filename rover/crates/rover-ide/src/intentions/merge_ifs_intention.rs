//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/MergeIfsIntention.kt

use rover_base::bundle::RsBundle;
use rover_base::ids::FileId;
use rover_base::text::TextRange;
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::{BinaryOperator, BoolOp, LogicOp, RsBlockExt, RsExprRsBinaryExprExt};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_db::edit::PsiTransactionError;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsBinaryExpr, RsBlock, RsExpr, RsIfExpr};
use rover_syntax::red::{SyntaxElement, SyntaxToken};
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::formatter::settings::RsCodeStyleSettings;
use crate::formatter::{CodeStyleSettings, RsFormattingModelBuilder};
use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::framework::{CommonCodeStyleSettings, format_ranges};
use crate::intentions::RsElementBaseIntentionAction;
use crate::utils::PsiModificationUtil;

/// Merges an `if` whose body is just another `if` into one: `if a { if b { ... } }` becomes
/// `if a && b { ... }`.
#[derive(Debug, Clone, Copy, Default)]
pub struct MergeIfsIntention;

#[derive(Debug, Clone)]
pub struct MergeIfsIntentionContext {
    pub if_expr_block: PsiNode<RsBlock>,
    pub nested_if_expr_block: Option<PsiNode<RsBlock>>,
    pub if_condition: PsiNode<RsExpr>,
    pub nested_if_condition: PsiNode<RsExpr>,
}

impl RsElementBaseIntentionAction for MergeIfsIntention {
    type Ctx = MergeIfsIntentionContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.merge.with.nested.if.expression", &[])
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
    ) -> Option<MergeIfsIntentionContext> {
        let if_expr = element.parent_ancestors().find_map(RsIfExpr::cast)?;
        if if_expr.if_().as_ref() != Some(element) {
            return None;
        }

        let if_expr_block = if_expr.block()?;
        let nested_if_expr = match PsiNode::new(if_expr_block.clone())
            .single_tail_stmt(db)?
            .syntax_node(db)
            .expr()?
        {
            RsExpr::IfExpr(nested_if_expr) => nested_if_expr,
            _ => return None,
        };

        let if_condition = if_expr.condition()?.expr()?;
        let nested_if_condition = nested_if_expr.condition()?;
        let nested_if_expr_block = nested_if_expr.block();

        if contains_let_expr(&if_condition) {
            return None;
        }
        if nested_if_condition
            .expr()
            .as_ref()
            .is_some_and(contains_let_expr)
        {
            return None;
        }
        if if_expr.else_branch().is_some() || nested_if_expr.else_branch().is_some() {
            return None;
        }
        if !PsiModificationUtil::can_replace(
            db,
            &SyntaxElement::Node(if_condition.syntax().clone()),
        ) {
            return None;
        }
        if nested_if_expr_block.is_some()
            && !PsiModificationUtil::can_replace(
                db,
                &SyntaxElement::Node(if_expr_block.syntax().clone()),
            )
        {
            return None;
        }

        Some(MergeIfsIntentionContext {
            if_expr_block: PsiNode::new(if_expr_block),
            nested_if_expr_block: nested_if_expr_block.map(PsiNode::new),
            if_condition: PsiNode::new(if_condition),
            nested_if_condition: PsiNode::new(nested_if_condition.expr()?),
        })
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: MergeIfsIntentionContext) {
        let db = ctx.db;
        let condition = Self::create_conjunction(
            db,
            &applicable.if_condition,
            &applicable.nested_if_condition,
        );
        let if_expr_block = applicable.if_expr_block.syntax(db);
        let Some(if_expr) = if_expr_block
            .parent()
            .filter(|it| RsIfExpr::can_cast(it.kind()))
        else {
            return;
        };
        let Some(file_id) = if_expr.file_id() else {
            return;
        };
        let range = if_expr.text_range();
        let old_len = db.file_text(file_id).map(|text| text.len());

        let mut editor = SyntaxEditor::new(if_expr_block.clone());
        editor.replace(
            applicable.if_condition.syntax(db),
            condition.syntax().clone(),
        );
        if let Some(nested_block) = &applicable.nested_if_expr_block {
            editor.replace(if_expr_block, nested_block.syntax(db));
        }
        let result = ctx.add_syntax_edit(editor).and_then(|()| ctx.commit());
        if let Err(error) = result {
            tracing::error!("cannot merge `if` expressions: {error}");
            return;
        }
        let new_len = db.file_text(file_id).map(|text| text.len());
        let (Some(old_len), Some(new_len)) = (old_len, new_len) else {
            return;
        };
        let end = i64::from(u32::from(range.end())) + new_len as i64 - old_len as i64;
        let Ok(end) = u32::try_from(end) else {
            return;
        };
        if let Err(error) = reformat(ctx, file_id, TextRange::new(range.start(), end.into())) {
            tracing::error!("cannot reformat the merged `if`: {error}");
        }
    }
}

impl MergeIfsIntention {
    fn create_conjunction(
        db: &RoverDb,
        expr1: &PsiNode<RsExpr>,
        expr2: &PsiNode<RsExpr>,
    ) -> RsExpr {
        let text1 = Self::get_text_for_conjunction_operand(db, expr1);
        let text2 = Self::get_text_for_conjunction_operand(db, expr2);
        RsPsiFactory::new().create_expression(&format!("{text1} && {text2}"))
    }

    /// The text of `expr` as an operand of `&&`, parenthesized if it is an `||` expression.
    fn get_text_for_conjunction_operand(db: &RoverDb, expr: &PsiNode<RsExpr>) -> String {
        let text = expr.text(db);
        match expr.cast::<RsBinaryExpr>() {
            Some(binary_expr)
                if binary_expr.operator_type(db)
                    == BinaryOperator::Bool(BoolOp::Logic(LogicOp::Or)) =>
            {
                format!("({text})")
            }
            _ => text,
        }
    }
}

fn contains_let_expr(expr: &RsExpr) -> bool {
    expr.syntax()
        .descendants()
        .any(|node| node.kind() == SyntaxKind::LET_EXPR.raw())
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
