//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/IfLetToMatchIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsBlock, RsEnumItem, RsExpr, RsIfExpr, RsPat};
use rover_syntax::red::SyntaxToken;

use crate::framework::action::ActionContext;
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;

/// Converts a chain of `if let ... else if let ...` matching the same expression into a `match`.
#[derive(Debug, Clone, Copy, Default)]
pub struct IfLetToMatchIntention;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct IfLetToMatchIntentionContext {
    pub if_stmt: PsiNode<RsIfExpr>,
    pub target: PsiNode<RsExpr>,
    pub match_arms: Vec<MatchArm>,
    pub else_body: Option<PsiNode<RsBlock>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MatchArm {
    pub pat: PsiNode<RsPat>,
    pub body: PsiNode<RsBlock>,
}

impl RsElementBaseIntentionAction for IfLetToMatchIntention {
    type Ctx = IfLetToMatchIntentionContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.convert.if.let.statement.to.match", &[])
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<IfLetToMatchIntentionContext> {
        todo!()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: IfLetToMatchIntentionContext) {
        todo!()
    }
}

impl IfLetToMatchIntention {
    /// The pattern of the arm covering everything `pats` don't: the remaining variant of
    /// `Option` or `Result`, `_` otherwise.
    fn missing_branch(
        db: &RoverDb,
        item: Option<&PsiNode<RsEnumItem>>,
        pats: &[PsiNode<RsPat>],
    ) -> String {
        todo!()
    }

    /// Extends `ctx` (or starts a new context) with the arm of `iflet` and of the `if let`s
    /// chained to it by `else`.
    fn extract_if_let_statement_if_any(
        db: &RoverDb,
        iflet: &PsiNode<RsIfExpr>,
        ctx: Option<IfLetToMatchIntentionContext>,
    ) -> Option<IfLetToMatchIntentionContext> {
        todo!()
    }

    fn all_option_or_result_variants_covered(
        db: &RoverDb,
        item: Option<&PsiNode<RsEnumItem>>,
        pats: &[PsiNode<RsPat>],
    ) -> bool {
        todo!()
    }
}

/// The name of the variant `pat` matches: its text up to the first `(`.
fn pat_name(db: &RoverDb, pat: &PsiNode<RsPat>) -> String {
    todo!()
}

fn is_possible_option_or_result_variant(db: &RoverDb, pat: &PsiNode<RsPat>) -> bool {
    todo!()
}
