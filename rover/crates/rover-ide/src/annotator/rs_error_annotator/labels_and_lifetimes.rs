//! Errors of labels, lifetimes and the `break` and `continue` expressions referring to them.

use rover_cargo::project::workspace::Edition;
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::*;
use rover_core::resolve::name_resolution::resolve_label_reference;
use rover_core::utils::rs_diagnostic::{RsDiagnostic, RsDiagnosticKind};
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsBlockExpr, RsBreakExpr, RsContExpr, RsLabel, RsLabelDecl, RsLifetime, RsLifetimeParameter,
};
use rover_syntax::names_validator::RsNamesValidator;
use rover_syntax::red::SyntaxToken;
use smol_str::SmolStr;

use crate::framework::annotator::token_key;

use super::{Checker, has_kind};

impl Checker<'_, '_> {
    pub(super) fn check_lifetime_parameter(
        &mut self,
        lifetime_parameter: &PsiNode<RsLifetimeParameter>,
    ) {
        let db = self.db;
        if is_illegal_lifetime_name(
            lifetime_parameter.name(db).as_deref(),
            lifetime_parameter.edition(db),
        ) {
            self.add(RsDiagnostic::new(
                lifetime_parameter.node_key(),
                RsDiagnosticKind::IllegalLifetimeName,
            ));
        }

        self.check_reserved_lifetime_name(lifetime_parameter);
        self.check_duplicates_in_context(lifetime_parameter);
    }

    fn check_reserved_lifetime_name(&mut self, lifetime_parameter: &PsiNode<RsLifetimeParameter>) {
        let Some(quote_identifier) = lifetime_parameter.syntax_node(self.db).quote_identifier()
        else {
            return;
        };
        let lifetime_name = quote_identifier.text();
        if RsNamesValidator::RESERVED_LIFETIME_NAMES.contains(&lifetime_name) {
            self.add(RsDiagnostic::new(
                lifetime_parameter.node_key(),
                RsDiagnosticKind::ReservedLifetimeNameError {
                    lifetime_name: SmolStr::new(lifetime_name),
                },
            ));
        }
    }

    pub(super) fn check_label(&mut self, label: &PsiNode<RsLabel>) {
        let db = self.db;
        let resolved = label
            .reference(db)
            .map(|it| it.multi_resolve(db))
            .unwrap_or_default();
        if resolved.is_empty() {
            let kind = if resolve_label_reference(db, label, true).is_empty() {
                RsDiagnosticKind::UndeclaredLabelError {
                    element: label.upcast(),
                }
            } else {
                RsDiagnosticKind::UnreachableLabelError {
                    element: label.upcast(),
                }
            };
            self.add(RsDiagnostic::new(label.node_key(), kind));
        }
        let label_name = label.reference_name(db).unwrap_or_default();
        if is_invalid_label_name(&label_name, label.edition(db)) {
            self.add(RsDiagnostic::new(
                label.node_key(),
                RsDiagnosticKind::InvalidLabelName { label_name },
            ));
        }
    }

    pub(super) fn check_label_decl(&mut self, label_decl: &PsiNode<RsLabelDecl>) {
        let db = self.db;
        let Some(label_name) = label_decl.name(db) else {
            return;
        };
        if is_invalid_label_name(&label_name, label_decl.edition(db)) {
            let element = label_decl
                .syntax_node(db)
                .quote_identifier()
                .map_or_else(|| label_decl.node_key(), |it| token_key(&it));
            self.add(RsDiagnostic::new(
                element,
                RsDiagnosticKind::InvalidLabelName { label_name },
            ));
        }
    }

    pub(super) fn check_lifetime(&mut self, lifetime: &PsiNode<RsLifetime>) {
        let db = self.db;
        if is_illegal_lifetime_name(lifetime.name(db).as_deref(), lifetime.edition(db)) {
            self.add(RsDiagnostic::new(
                lifetime.node_key(),
                RsDiagnosticKind::IllegalLifetimeName,
            ));
        }

        if !lifetime.is_predefined(db)
            && lifetime
                .reference(db)
                .map(|it| it.multi_resolve(db))
                .unwrap_or_default()
                .is_empty()
        {
            self.add(RsDiagnostic::new(
                lifetime.node_key(),
                RsDiagnosticKind::UndeclaredLifetimeError {
                    lifetime: lifetime.clone(),
                },
            ));
        }
    }

    pub(super) fn check_break_expr(&mut self, expr: &PsiNode<RsBreakExpr>) {
        let break_ = expr.syntax_node(self.db).break_();
        self.check_label_reference_owner(expr, break_);
        self.check_label_ref_owner_placement_correctness(expr);
    }

    pub(super) fn check_cont_expr(&mut self, expr: &PsiNode<RsContExpr>) {
        let continue_ = expr.syntax_node(self.db).continue_();
        self.check_label_reference_owner(expr, continue_);
        self.check_label_ref_owner_placement_correctness(expr);
    }

    /// Reports `break` and `continue` without a label inside a labeled block. `keyword` is the
    /// keyword of the expression.
    fn check_label_reference_owner(
        &mut self,
        expr: &impl RsLabelReferenceOwner,
        keyword: Option<SyntaxToken>,
    ) {
        let db = self.db;
        if expr.label(db).is_some() {
            return;
        }
        let Some(AnyRsLabeledExpression::BlockExpr(block)) =
            expr.ancestors_of_type::<AnyRsLabeledExpression>(db).next()
        else {
            return;
        };
        if block.label_decl(db).is_some() {
            let Some(keyword) = keyword else {
                return;
            };
            self.add(RsDiagnostic::new(
                token_key(&keyword),
                RsDiagnosticKind::UnlabeledControlFlowExpr,
            ));
        }
    }

    /// Detects E0267, E0268: `break` or `continue` used outside of a loop
    fn check_label_ref_owner_placement_correctness(&mut self, expr: &impl RsLabelReferenceOwner) {
        let db = self.db;
        let operator = token_key(&expr.operator(db));
        for ancestor in expr.ancestors(db) {
            // Inside a loop, all is good
            if AnyRsLooplikeExpr::can_cast(ancestor.raw_kind()) {
                return;
            }
            // `let x = 'foo: { break 'foo 1; };` is allowed (without the `'foo` label it would
            // be invalid)
            if ancestor
                .cast::<RsBlockExpr>()
                .is_some_and(|it| it.syntax_node(db).label_decl().is_some())
            {
                return;
            }
            // Reached the function definition: can't be in a loop
            if has_kind(&ancestor, SyntaxKind::FUNCTION) {
                break;
            }
            if has_kind(&ancestor, SyntaxKind::LAMBDA_EXPR) {
                self.add(RsDiagnostic::new(
                    operator,
                    RsDiagnosticKind::LoopOnlyKeywordUsedInClosureError,
                ));
                return;
            }
        }
        // Not inside a loop
        self.add(RsDiagnostic::new(
            operator,
            RsDiagnosticKind::LoopOnlyKeywordUsedOutsideOfLoopError,
        ));
    }
}

fn is_illegal_lifetime_name(name: Option<&str>, edition: Option<Edition>) -> bool {
    let Some(name) = name else {
        return false;
    };
    if RsNamesValidator::RESERVED_LIFETIME_NAMES.contains(&name) {
        return false;
    }
    let mut chars = name.chars();
    chars.next();
    keywords(edition).contains(&chars.as_str())
}

fn is_invalid_label_name(name: &str, edition: Option<Edition>) -> bool {
    keywords(edition).contains(&name.strip_prefix('\'').unwrap_or(name))
}

fn keywords(edition: Option<Edition>) -> &'static [&'static str] {
    match edition {
        Some(edition) if edition <= Edition::Edition2015 => KEYWORDS_EDITION_2015,
        _ => KEYWORDS_EDITION_2018,
    }
}

const KEYWORDS_EDITION_2015: &[&str] = &[
    "abstract", "become", "box", "do", "final", "macro", "override", "priv", "typeof", "unsized",
    "virtual", "yield", "as", "break", "const", "continue", "crate", "else", "enum", "extern",
    "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub",
    "ref", "return", "self", "Self", "static", "struct", "super", "trait", "true", "type",
    "unsafe", "use", "where", "while",
];

const KEYWORDS_EDITION_2018: &[&str] = &[
    "abstract", "become", "box", "do", "final", "macro", "override", "priv", "typeof", "unsized",
    "virtual", "yield", "as", "break", "const", "continue", "crate", "else", "enum", "extern",
    "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub",
    "ref", "return", "self", "Self", "static", "struct", "super", "trait", "true", "type",
    "unsafe", "use", "where", "while", "async", "await", "dyn", "try",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn illegal_lifetime_names_depend_on_edition() {
        assert!(is_illegal_lifetime_name(
            Some("'fn"),
            Some(Edition::Edition2015)
        ));
        assert!(!is_illegal_lifetime_name(
            Some("'async"),
            Some(Edition::Edition2015)
        ));
        assert!(is_illegal_lifetime_name(
            Some("'async"),
            Some(Edition::Edition2018)
        ));
        assert!(is_illegal_lifetime_name(Some("'async"), None));
        assert!(!is_illegal_lifetime_name(Some("'static"), None));
        assert!(!is_illegal_lifetime_name(Some("'a"), None));
        assert!(!is_illegal_lifetime_name(None, None));
    }

    #[test]
    fn invalid_label_names() {
        assert!(is_invalid_label_name("'loop", None));
        assert!(is_invalid_label_name("'dyn", Some(Edition::Edition2021)));
        assert!(!is_invalid_label_name("'dyn", Some(Edition::Edition2015)));
        assert!(!is_invalid_label_name("'outer", None));
    }
}
