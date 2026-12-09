//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/surroundWith/statement/RsWithLoopSurrounder.kt

use rover_base::bundle::RsBundle;
use rover_base::text::TextRange;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsBlock, RsLoopExpr};
use rover_syntax::red::SyntaxElement;

use crate::framework::Surrounder;
use crate::framework::action::ActionContext;
use crate::surround_with::statement::rs_statements_surrounder_base::{
    RsStatementsSurrounderBase, SimpleBlock,
};

#[derive(Debug, Clone, Copy, Default)]
pub struct RsWithLoopSurrounder;

impl RsStatementsSurrounderBase for RsWithLoopSurrounder {
    type Template = RsLoopExpr;

    fn create_template(&self) -> (RsLoopExpr, RsBlock) {
        let template = RsLoopExpr::cast(
            RsPsiFactory::new()
                .create_expression("loop {}")
                .syntax()
                .clone(),
        )
        .expect("invariant: the template text is a RsLoopExpr");
        let block = template
            .block()
            .expect("invariant: the template has a block");
        (template, block)
    }
}

impl SimpleBlock for RsWithLoopSurrounder {}

impl Surrounder for RsWithLoopSurrounder {
    fn get_template_description(&self) -> String {
        RsBundle::message("action.loop.text", &[])
    }

    fn is_applicable(&self, _db: &RoverDb, elements: &[SyntaxElement]) -> bool {
        RsStatementsSurrounderBase::is_applicable(self, elements)
    }

    fn surround_elements(
        &self,
        ctx: &mut ActionContext<'_>,
        elements: &[SyntaxElement],
    ) -> Option<TextRange> {
        SimpleBlock::surround_elements(self, ctx, elements)
    }
}
