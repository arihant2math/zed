//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/template/postfix/MatchPostfixTemplate.kt

use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::types::ty::Ty;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsBlockExpr, RsExpr, RsMatchBody, RsMatchExpr};

use crate::framework::{ActionContext, Editor};
use crate::template::postfix::{
    PostfixTemplateExpressionSelector, PostfixTemplateWithExpressionSelector, RsExprParentsSelector,
};

/// `match expr { ... }` with the arms needed for exhaustiveness.
pub struct MatchPostfixTemplate {
    selector: RsExprParentsSelector,
}

impl MatchPostfixTemplate {
    pub fn new() -> MatchPostfixTemplate {
        MatchPostfixTemplate {
            selector: RsExprParentsSelector::default(),
        }
    }
}

impl PostfixTemplateWithExpressionSelector for MatchPostfixTemplate {
    fn presentable_name(&self) -> &str {
        "match"
    }

    fn example(&self) -> &str {
        "match expr {...}"
    }

    fn selector(&self) -> &dyn PostfixTemplateExpressionSelector {
        &self.selector
    }

    /// Replaces the expression with a `match` built by the processor for its type, normalizes
    /// the arms and lets the user fill the placeholders.
    fn expand_for_choose_expression(
        &self,
        ctx: &mut ActionContext<'_>,
        expression: &PsiNode<RsNode>,
    ) {
        todo!()
    }
}

/// Runs a template over `elements_to_replace`, or moves the caret into the block of the first
/// arm if there is nothing to replace; the caret ends up in that block either way.
fn fill_arms_placeholders(
    ctx: &mut ActionContext<'_>,
    elements_to_replace: Vec<PsiNode<RsNode>>,
    match_: &PsiNode<RsMatchExpr>,
) {
    todo!()
}

fn move_caret_to_match_arm_block(
    db: &RoverDb,
    editor: &mut Editor,
    block_expr: &PsiNode<RsBlockExpr>,
) {
    todo!()
}

fn get_match_processor(
    db: &RoverDb,
    ty: &Ty,
    context: &PsiNode<RsNode>,
) -> &'static dyn MatchProcessor {
    todo!()
}

trait MatchProcessor: Sync {
    fn create_match(
        &self,
        db: &RoverDb,
        factory: &RsPsiFactory,
        expression: &PsiNode<RsExpr>,
    ) -> RsMatchExpr;

    fn normalize_match(&self, _ctx: &mut ActionContext<'_>, _match_expr: &PsiNode<RsMatchExpr>) {}

    fn get_elements_to_replace(
        &self,
        _db: &RoverDb,
        _match_body: &PsiNode<RsMatchBody>,
    ) -> Vec<PsiNode<RsNode>> {
        Vec::new()
    }
}

/// `match expr {}` completed with the missing arms, or a wildcard arm if none are missing.
struct GenericMatchProcessor;

impl MatchProcessor for GenericMatchProcessor {
    fn create_match(
        &self,
        db: &RoverDb,
        factory: &RsPsiFactory,
        expression: &PsiNode<RsExpr>,
    ) -> RsMatchExpr {
        todo!()
    }

    fn normalize_match(&self, ctx: &mut ActionContext<'_>, match_expr: &PsiNode<RsMatchExpr>) {
        todo!()
    }

    fn get_elements_to_replace(
        &self,
        db: &RoverDb,
        match_body: &PsiNode<RsMatchBody>,
    ) -> Vec<PsiNode<RsNode>> {
        todo!()
    }
}

/// `match expr { "" => {} _ => {} }` for string slices.
trait StringLikeMatchProcessor: Sync {
    fn expression_to_text(&self, db: &RoverDb, expression: &PsiNode<RsExpr>) -> String {
        expression.text(db)
    }
}

impl<T: StringLikeMatchProcessor> MatchProcessor for T {
    fn create_match(
        &self,
        db: &RoverDb,
        factory: &RsPsiFactory,
        expression: &PsiNode<RsExpr>,
    ) -> RsMatchExpr {
        todo!()
    }

    /// The `""` pattern of the first arm.
    fn get_elements_to_replace(
        &self,
        db: &RoverDb,
        match_body: &PsiNode<RsMatchBody>,
    ) -> Vec<PsiNode<RsNode>> {
        todo!()
    }
}

struct StrMatchProcessor;

impl StringLikeMatchProcessor for StrMatchProcessor {}

/// Matches on `expr.as_str()` for `String`s.
struct StringMatchProcessor;

impl StringLikeMatchProcessor for StringMatchProcessor {
    fn expression_to_text(&self, db: &RoverDb, expression: &PsiNode<RsExpr>) -> String {
        format!("{}.as_str()", expression.text(db))
    }
}

/// Completes `match` with the missing arms and lets the user fill the wildcard placeholders.
pub fn fill_match_arms(ctx: &mut ActionContext<'_>, match_: &PsiNode<RsMatchExpr>) {
    todo!()
}
