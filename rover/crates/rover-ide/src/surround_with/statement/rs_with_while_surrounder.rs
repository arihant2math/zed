//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/surroundWith/statement/RsWithWhileSurrounder.kt

use rover_base::bundle::RsBundle;
use rover_base::text::TextRange;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsBlock, RsWhileExpr};
use rover_syntax::red::SyntaxElement;

use crate::framework::Surrounder;
use crate::framework::action::ActionContext;
use crate::surround_with::statement::rs_statements_surrounder_base::{
    BlockWithCondition, RsStatementsSurrounderBase,
};

#[derive(Debug, Clone, Copy, Default)]
pub struct RsWithWhileSurrounder;

impl RsStatementsSurrounderBase for RsWithWhileSurrounder {
    type Template = RsWhileExpr;

    fn create_template(&self) -> (RsWhileExpr, RsBlock) {
        let template = RsWhileExpr::cast(
            RsPsiFactory::new()
                .create_expression("while a {}")
                .syntax()
                .clone(),
        )
        .expect("invariant: the template text is a RsWhileExpr");
        let block = template
            .block()
            .expect("invariant: the template has a block");
        (template, block)
    }
}

impl BlockWithCondition for RsWithWhileSurrounder {
    fn condition_range(&self, expression: &RsWhileExpr) -> TextRange {
        expression
            .condition()
            .expect("invariant: the surrounded expression has a condition")
            .syntax()
            .text_range()
    }
}

impl Surrounder for RsWithWhileSurrounder {
    fn get_template_description(&self) -> String {
        RsBundle::message("action.while.text", &[])
    }

    fn is_applicable(&self, _db: &RoverDb, elements: &[SyntaxElement]) -> bool {
        RsStatementsSurrounderBase::is_applicable(self, elements)
    }

    fn surround_elements(
        &self,
        ctx: &mut ActionContext<'_>,
        elements: &[SyntaxElement],
    ) -> Option<TextRange> {
        BlockWithCondition::surround_elements(self, ctx, elements)
    }
}
