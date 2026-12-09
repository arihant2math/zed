//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/injected/RsRegExpInjector.kt

use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsLitExpr;

use crate::injected::{MultiHostInjector, MultiHostRegistrar};
use crate::psi::element::{PsiNode, RsNode};

/// Injects RegExpr language to a string literals in context like
/// `Regex::new("...")` and `RegexSet::new(&["...", "...", "..."])`
#[derive(Debug, Clone, Copy, Default)]
pub struct RsRegExpInjector;

impl MultiHostInjector for RsRegExpInjector {
    fn elements_to_inject_in(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::LIT_EXPR]
    }

    fn get_languages_to_inject(
        &self,
        db: &RoverDb,
        registrar: &mut MultiHostRegistrar,
        context: &PsiNode<RsNode>,
    ) {
        todo!()
    }
}

impl RsRegExpInjector {
    fn should_inject(&self, db: &RoverDb, context: &PsiNode<RsLitExpr>) -> bool {
        todo!()
    }

    /// `Regex::new("...")`
    fn is_regex_new(&self, db: &RoverDb, context: &PsiNode<RsLitExpr>) -> bool {
        todo!()
    }

    /// `RegexSet::new(&["...", "...", "..."])`
    fn is_regex_set_new(&self, db: &RoverDb, context: &PsiNode<RsLitExpr>) -> bool {
        todo!()
    }
}
