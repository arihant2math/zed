//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/annotator/RsLiteralAnnotator.kt

use rover_base::bundle::RsBundle;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsLitExpr;
use rover_syntax::literal::{RsLitExprExt, RsLiteralKind, RsLiteralKindKind};
use rover_syntax::red::SyntaxElement;

use crate::annotator::annotator_base::AnnotatorBase;
use crate::framework::annotator::{AnnotationHolder, HighlightSeverity};

/// Reports invalid literal suffixes, empty or too long character literals and unclosed quotes.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsLiteralAnnotator;

impl AnnotatorBase for RsLiteralAnnotator {
    const NAME: &'static str = "RsLiteralAnnotator";

    fn annotate_internal(
        &self,
        _db: &RoverDb,
        element: &SyntaxElement,
        holder: &mut AnnotationHolder,
    ) {
        let Some(lit_expr) = element
            .as_node()
            .and_then(|node| RsLitExpr::cast(node.clone()))
        else {
            return;
        };
        let Some(literal) = lit_expr.kind() else {
            return;
        };
        let display_name = display_name(literal.element_type);

        if literal.kind != RsLiteralKindKind::Boolean {
            check_suffix(&literal, display_name, holder);
        }

        if matches!(literal.kind, RsLiteralKindKind::Char { .. }) {
            let message = match literal.text_value() {
                None => Some(RsBundle::message("empty.0", &[&display_name])),
                Some(value) if value.is_empty() => {
                    Some(RsBundle::message("empty.0", &[&display_name]))
                }
                Some(value) if value.chars().count() > 1 => Some(RsBundle::message(
                    "too.many.characters.in.0",
                    &[&display_name],
                )),
                Some(_) => None,
            };
            if let Some(message) = message {
                holder
                    .new_annotation(HighlightSeverity::Error, message)
                    .create();
            }
        }

        let is_text_literal = matches!(
            literal.kind,
            RsLiteralKindKind::String { .. } | RsLiteralKindKind::Char { .. }
        );
        if is_text_literal && literal.has_unpaired_quotes() {
            holder
                .new_annotation(
                    HighlightSeverity::Error,
                    RsBundle::message("inspection.message.unclosed", &[&display_name]),
                )
                .create();
        }
    }
}

fn check_suffix(literal: &RsLiteralKind, display_name: &str, holder: &mut AnnotationHolder) {
    let Some(suffix) = literal.suffix().filter(|suffix| !suffix.is_empty()) else {
        return;
    };
    let valid_suffixes = literal.valid_suffixes();
    if valid_suffixes.contains(&suffix) {
        return;
    }
    let message = if valid_suffixes.is_empty() {
        RsBundle::message("inspection.message.with.suffix.invalid", &[&display_name])
    } else {
        let valid_suffixes = valid_suffixes
            .iter()
            .map(|suffix| format!("'{suffix}'"))
            .collect::<Vec<_>>()
            .join(", ");
        RsBundle::message(
            "inspection.message.invalid.suffix.for.suffix.must.be.one",
            &[&suffix, &display_name, &valid_suffixes],
        )
    };
    holder
        .new_annotation(HighlightSeverity::Error, message)
        .create();
}

/// The name of a literal token kind in messages, e.g. `integer literal`.
fn display_name(kind: SyntaxKind) -> &'static str {
    match kind {
        SyntaxKind::INTEGER_LITERAL => "integer literal",
        SyntaxKind::FLOAT_LITERAL => "float literal",

        SyntaxKind::CHAR_LITERAL => "char literal",
        SyntaxKind::BYTE_LITERAL => "byte literal",

        SyntaxKind::STRING_LITERAL => "string literal",
        SyntaxKind::BYTE_STRING_LITERAL => "byte string literal",
        SyntaxKind::CSTRING_LITERAL => "C string literal",

        SyntaxKind::RAW_STRING_LITERAL => "raw string literal",
        SyntaxKind::RAW_BYTE_STRING_LITERAL => "raw byte string literal",
        SyntaxKind::RAW_CSTRING_LITERAL => "raw C string literal",

        _ => kind.debug_name(),
    }
}
