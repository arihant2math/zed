//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsPatRange.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsPatConst, RsPatRange};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::red::SyntaxToken;

use crate::psi::element::PsiNode;

pub trait RsPatRangeExt {
    /// `a..=b` or `a...b`
    fn is_inclusive(&self, db: &RoverDb) -> bool;

    /// `a..b`
    fn is_exclusive(&self, db: &RoverDb) -> bool;

    /// The `..`, `...` or `..=` token.
    fn op(&self, db: &RoverDb) -> Option<SyntaxToken>;

    /// The bound before the operator.
    fn start(&self, db: &RoverDb) -> Option<PsiNode<RsPatConst>>;

    /// The bound after the operator.
    fn end(&self, db: &RoverDb) -> Option<PsiNode<RsPatConst>>;
}

impl RsPatRangeExt for PsiNode<RsPatRange> {
    fn is_inclusive(&self, db: &RoverDb) -> bool {
        let syntax = self.syntax_node(db);
        syntax.dotdotdot().is_some() || syntax.dotdoteq().is_some()
    }

    fn is_exclusive(&self, db: &RoverDb) -> bool {
        self.syntax_node(db).dotdot().is_some()
    }

    fn op(&self, db: &RoverDb) -> Option<SyntaxToken> {
        let syntax = self.syntax_node(db);
        syntax
            .dotdot()
            .or_else(|| syntax.dotdotdot())
            .or_else(|| syntax.dotdoteq())
    }

    fn start(&self, db: &RoverDb) -> Option<PsiNode<RsPatConst>> {
        let op = self.op(db)?;
        self.syntax_node(db)
            .pat_const_list()
            .next()
            .filter(|it| it.syntax().text_range().end() <= op.text_range().start())
            .map(PsiNode::new)
    }

    fn end(&self, db: &RoverDb) -> Option<PsiNode<RsPatConst>> {
        let op = self.op(db)?;
        self.syntax_node(db)
            .pat_const_list()
            .last()
            .filter(|it| it.syntax().text_range().start() >= op.text_range().end())
            .map(PsiNode::new)
    }
}
