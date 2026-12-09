//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsLiteralSuffixCompletionProvider.kt

use rover_core::lang_core::DbPsiPattern;
use rover_core::psi::completion_utils::original_or_self;
use rover_core::psi::element::PsiNode;
use rover_core::types::ty::{TyFloat, TyInteger};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsLitExpr;
use rover_syntax::literal::{RsLitExprExt, RsLiteralKind, RsLiteralKindKind};
use rover_syntax::pattern::{ProcessingContext, psi_element, psi_element_of};
use rover_syntax::red::SyntaxNode;

use crate::completion::rs_completion_provider::RsCompletionProvider;
use crate::framework::completion::{
    CompletionParameters, CompletionProvider, CompletionResultSet, LookupElement,
};

/// Completes the type suffixes of number literals without a suffix: `1i3` -> `1i32`.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsLiteralSuffixCompletionProvider;

impl CompletionProvider for RsLiteralSuffixCompletionProvider {
    fn add_completion_variants(
        &self,
        db: &RoverDb,
        parameters: &CompletionParameters,
        _context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        let Some(literal) = parameters
            .position
            .parent()
            .and_then(|parent| original_literal_kind(db, parent))
        else {
            return;
        };
        for suffix in get_valid_suffixes(&literal.text) {
            try_to_complete_suffix(suffix, &literal.text, result);
        }
    }
}

impl RsCompletionProvider for RsLiteralSuffixCompletionProvider {
    fn element_pattern(&self) -> DbPsiPattern {
        DbPsiPattern::new(
            psi_element().with_parent(psi_element_of::<RsLitExpr>()),
            "isLiteralNumberWithoutExistingSuffix",
            |db, element, _| {
                let Some(literal) = element.parent() else {
                    return false;
                };
                let Some(kind) = original_literal_kind(db, literal) else {
                    return false;
                };
                let suffix = match kind.kind {
                    RsLiteralKindKind::Integer | RsLiteralKindKind::Float => kind.suffix(),
                    _ => None,
                };
                suffix.is_some_and(|suffix| {
                    !TyInteger::NAMES
                        .into_iter()
                        .chain(TyFloat::NAMES)
                        .any(|name| suffix.contains(name))
                })
            },
        )
        .into()
    }
}

/// The kind of the literal `literal`, or of the literal in the original file if `literal` is
/// in the file copy completion runs on.
fn original_literal_kind(db: &RoverDb, literal: SyntaxNode) -> Option<RsLiteralKind> {
    let literal = PsiNode::new(RsLitExpr::cast(literal)?);
    original_or_self(db, &literal).syntax_node(db).kind()
}

fn get_valid_suffixes(literal: &str) -> Vec<&'static str> {
    if literal.contains('.') || literal.contains('e') {
        return TyFloat::NAMES.to_vec();
    }
    if literal.starts_with("0b") || literal.starts_with("0o") {
        return TyInteger::NAMES.to_vec();
    }
    TyInteger::NAMES
        .into_iter()
        .chain(TyFloat::NAMES)
        .collect()
}

/// In `1i3/*caret*/`, `i32` is the suffix to complete: the common part `i3` is removed from the
/// suffix, otherwise the result would be `1i3i32`.
fn try_to_complete_suffix(suffix: &str, literal: &str, result: &mut CompletionResultSet) {
    for suffix_prefix in all_non_empty_prefixes(suffix) {
        if literal.ends_with(suffix_prefix) {
            let rest = &suffix[suffix_prefix.len()..];
            result.add_element(LookupElement::create(format!("{literal}{rest}")));
            break;
        }
    }
}

fn all_non_empty_prefixes(text: &str) -> impl Iterator<Item = &str> {
    text.char_indices()
        .map(move |(i, c)| &text[..i + c.len_utf8()])
}
