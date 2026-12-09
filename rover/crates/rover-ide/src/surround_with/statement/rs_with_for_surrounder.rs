//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/surroundWith/statement/RsWithForSurrounder.kt

use rover_base::bundle::RsBundle;
use rover_base::text::TextRange;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsBlock, RsForExpr};
use rover_syntax::red::SyntaxElement;

use crate::framework::Surrounder;
use crate::framework::action::ActionContext;
use crate::surround_with::statement::rs_statements_surrounder_base::{
    BlockWithCondition, RsStatementsSurrounderBase,
};

#[derive(Debug, Clone, Copy, Default)]
pub struct RsWithForSurrounder;

impl RsStatementsSurrounderBase for RsWithForSurrounder {
    type Template = RsForExpr;

    fn create_template(&self) -> (RsForExpr, RsBlock) {
        let template = RsForExpr::cast(
            RsPsiFactory::new()
                .create_expression("for a in b {}")
                .syntax()
                .clone(),
        )
        .expect("invariant: the template text is a RsForExpr");
        let block = template
            .block()
            .expect("invariant: the template has a block");
        (template, block)
    }
}

impl BlockWithCondition for RsWithForSurrounder {
    fn condition_range(&self, expression: &RsForExpr) -> TextRange {
        let start = expression
            .pat()
            .expect("invariant: the surrounded expression has a pattern")
            .syntax()
            .text_range()
            .start();
        let end = expression
            .expr()
            .expect("invariant: the surrounded expression has an iterable")
            .syntax()
            .text_range()
            .end();
        TextRange::new(start, end)
    }
}

impl Surrounder for RsWithForSurrounder {
    fn get_template_description(&self) -> String {
        RsBundle::message("action.for.text", &[])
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
