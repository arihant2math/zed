//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/injected/RsRegExpInjector.kt

use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsCallExpr, RsLitExpr, RsPathExpr};
use rover_syntax::literal::{RsLitExprExt as _, RsLiteralKindKind};

use crate::injected::{InjectedLanguage, MultiHostInjector, MultiHostRegistrar};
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
        let Some(context) = context.cast::<RsLitExpr>() else {
            return;
        };
        let Some(literal) = context.syntax_node(db).kind() else {
            return;
        };
        if !matches!(literal.kind, RsLiteralKindKind::String { .. }) {
            return;
        }
        let Some(range) = literal.offsets().and_then(|offsets| offsets.value) else {
            return;
        };
        if self.should_inject(db, &context) {
            registrar
                .start_injecting(InjectedLanguage::RegExp)
                .add_place(None, None, context.node_key(), range)
                .done_injecting();
        }
    }
}

impl RsRegExpInjector {
    fn should_inject(&self, db: &RoverDb, context: &PsiNode<RsLitExpr>) -> bool {
        self.is_regex_new(db, context) || self.is_regex_set_new(db, context)
    }

    /// `Regex::new("...")`
    fn is_regex_new(&self, db: &RoverDb, context: &PsiNode<RsLitExpr>) -> bool {
        // A syntactic check: resolving the callee can be too slow for the callers of injectors.
        let parent = context.parent(db).and_then(|parent| parent.parent(db));
        callee_path_text(db, parent).is_some_and(|text| text == "Regex::new")
    }

    /// `RegexSet::new(&["...", "...", "..."])`
    fn is_regex_set_new(&self, db: &RoverDb, context: &PsiNode<RsLitExpr>) -> bool {
        // `RegexSet::new` cannot be resolved because it is implemented by a macro
        let ancestor = context
            .parent(db)
            .and_then(|parent| parent.parent(db))
            .and_then(|parent| parent.parent(db))
            .and_then(|parent| parent.parent(db));
        callee_path_text(db, ancestor).is_some_and(|text| text == "RegexSet::new")
    }
}

/// The text of the path of the callee of `call` if it is a call of a path expression.
fn callee_path_text(db: &RoverDb, call: Option<PsiNode<RsNode>>) -> Option<String> {
    let call = call?.cast::<RsCallExpr>()?;
    let callee = call.expr(db)?.cast::<RsPathExpr>()?;
    Some(callee.path(db)?.text(db))
}
