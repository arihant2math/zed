//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/DemorgansLawIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::psi::ext::{BinaryOperator, BoolOp, LogicOp};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsBinaryExpr, RsExpr};
use rover_syntax::red::SyntaxToken;

use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;

/// Applies De Morgan's law to a chain of `&&` or `||`: `a && b` becomes `!(!a || !b)`.
#[derive(Debug, Clone, Copy, Default)]
pub struct DemorgansLawIntention;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DemorgansLawIntentionContext {
    pub binary_expr: PsiNode<RsBinaryExpr>,
    pub binary_op_type: BinaryOperator,
}

impl RsElementBaseIntentionAction for DemorgansLawIntention {
    type Ctx = DemorgansLawIntentionContext;

    fn text(&self) -> String {
        String::new()
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.demorgan.s.law", &[])
    }

    fn text_for(&self, ctx: &DemorgansLawIntentionContext) -> String {
        match ctx.binary_op_type {
            BinaryOperator::Bool(BoolOp::Logic(LogicOp::And)) => {
                RsBundle::message("intention.name.demorgan.s.law.replace.with2", &[])
            }
            BinaryOperator::Bool(BoolOp::Logic(LogicOp::Or)) => {
                RsBundle::message("intention.name.demorgan.s.law.replace.with", &[])
            }
            _ => String::new(),
        }
    }

    fn attribute_macro_handling_strategy(&self) -> InvokeInside {
        InvokeInside::MacroCall
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<DemorgansLawIntentionContext> {
        todo!()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: DemorgansLawIntentionContext) {
        todo!()
    }
}

impl DemorgansLawIntention {
    fn get_topmost_binary_expr_with_same_op_type(
        db: &RoverDb,
        expr: &PsiNode<RsBinaryExpr>,
    ) -> PsiNode<RsBinaryExpr> {
        todo!()
    }

    fn apply_demorgan(
        ctx: &mut ActionContext<'_>,
        top_bin_expr: &PsiNode<RsBinaryExpr>,
        op_type: BinaryOperator,
    ) {
        todo!()
    }

    /// Whether the converted expression with operator `op_type` needs no parentheses as an
    /// operand of `element`.
    fn can_omit_parens_for(db: &RoverDb, element: &PsiNode<RsNode>, op_type: LogicOp) -> bool {
        todo!()
    }

    fn is_conjunction_expression(
        db: &RoverDb,
        expression: &PsiNode<RsExpr>,
        op_type: BinaryOperator,
    ) -> bool {
        todo!()
    }

    fn convert_leaf_expression(db: &RoverDb, condition: &PsiNode<RsExpr>) -> String {
        todo!()
    }

    fn convert_conjunction_expression(
        db: &RoverDb,
        exp: &PsiNode<RsBinaryExpr>,
        op_type: BinaryOperator,
    ) -> Option<String> {
        todo!()
    }
}
