//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/surroundWith/statement/RsWithBlockSurrounder.kt

use rover_base::text::TextRange;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsBlock, RsBlockExpr};
use rover_syntax::red::SyntaxElement;

use rover_core::psi::rs_psi_factory::RsPsiFactory;

use crate::framework::Surrounder;
use crate::framework::action::ActionContext;
use crate::surround_with::statement::rs_statements_surrounder_base::{
    RsStatementsSurrounderBase, SimpleBlock,
};

#[derive(Debug, Clone, Copy, Default)]
pub struct RsWithBlockSurrounder;

impl RsStatementsSurrounderBase for RsWithBlockSurrounder {
    type Template = RsBlockExpr;

    fn create_template(&self) -> (RsBlockExpr, RsBlock) {
        let block_expr = RsPsiFactory::new().create_block_expr("");
        let block = block_expr
            .block()
            .expect("invariant: a block expression has a block");
        (block_expr, block)
    }
}

impl SimpleBlock for RsWithBlockSurrounder {}

impl Surrounder for RsWithBlockSurrounder {
    fn get_template_description(&self) -> String {
        "{}".to_owned()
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
