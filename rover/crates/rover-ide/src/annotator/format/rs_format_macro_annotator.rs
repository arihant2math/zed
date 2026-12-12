//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/annotator/format/RsFormatMacroAnnotator.kt

use rover_base::openapiext::utils::is_unit_test_mode;
use rover_core::injected::rs_doctest_language_injector::RsDoctestLanguageInjectorRsElementExt;
use rover_core::macros::macro_expansion_manager::{MacroExpansionMode, macro_expansion_manager};
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::{CfgUtilsExt, RsNamedElement, RsReferenceElement};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsExpr, RsFormatMacroArg, RsMacro, RsMacroCall};
use rover_syntax::red::SyntaxElement;

use crate::annotator::AnnotatorBase;
use crate::annotator::format::{
    ErrorAnnotation, FormatContext, build_parameters, check_arguments, check_parameters,
    check_syntax_errors, get_format_macro_ctx, highlight_parameters_inside,
    highlight_parameters_outside, parse_parameters,
};
use crate::fixes::AddFormatStringFix;
use crate::framework::annotator::{AnnotationHolder, HighlightSeverity, add_to_holder};

/// Checks the format strings and the arguments of the standard library format macros
/// (`format!`, `println!`, `write!`, ...) and highlights the format parameters.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsFormatMacroAnnotator;

impl AnnotatorBase for RsFormatMacroAnnotator {
    const NAME: &'static str = "RsFormatMacroAnnotator";

    fn annotate_internal(
        &self,
        db: &RoverDb,
        element: &SyntaxElement,
        holder: &mut AnnotationHolder,
    ) {
        let Some(format_macro) = element
            .clone()
            .into_node()
            .and_then(RsMacroCall::cast)
            .map(PsiNode::new)
        else {
            return;
        };
        if !format_macro.exists_after_expansion(db) {
            return;
        }

        let Some(resolved_macro) = format_macro
            .syntax_node(db)
            .path()
            .map(PsiNode::new)
            .and_then(|path| path.reference(db))
            .and_then(|reference| reference.resolve(db))
            .and_then(|it| it.cast::<PsiNode<RsMacro>>())
        else {
            return;
        };
        let Some((macro_pos, macro_args)) =
            get_format_macro_ctx(db, &format_macro, &resolved_macro)
        else {
            return;
        };

        let parse_ctx = macro_args
            .get(macro_pos)
            .and_then(|arg| arg.try_syntax_node(db)?.expr())
            .and_then(|expr| match expr {
                RsExpr::LitExpr(lit) => Some(PsiNode::new(lit)),
                _ => None,
            })
            .and_then(|lit| parse_parameters(db, &lit));
        let Some(parse_ctx) = parse_ctx else {
            self.annotate_missing_format_string(
                db,
                &format_macro,
                &resolved_macro,
                &macro_args,
                macro_pos,
                holder,
            );
            return;
        };

        let errors = check_syntax_errors(&parse_ctx);
        for error in &errors {
            self.add_annotation(db, holder, error, &format_macro);
        }

        if !holder.is_batch_mode() {
            highlight_parameters_outside(&parse_ctx, holder);
        }

        // skip advanced checks and highlighting if there are syntax errors
        if !errors.is_empty() {
            return;
        }

        if !holder.is_batch_mode() {
            highlight_parameters_inside(&parse_ctx, holder);
        }

        let suppress_trait_errors = !is_unit_test_mode()
            && (!matches!(
                macro_expansion_manager(db).macro_expansion_mode(db),
                MacroExpansionMode::New { .. }
            ) || format_macro.is_doctest_injection(db));

        let parameters = build_parameters(&parse_ctx);
        let arguments = macro_args[macro_pos + 1..].to_vec();
        let ctx = FormatContext::new(db, parameters, arguments, format_macro.clone());

        let mut annotations = check_parameters(db, &ctx);
        annotations.extend(check_arguments(db, &ctx));

        for annotation in &annotations {
            if suppress_trait_errors && annotation.is_trait_error {
                continue;
            }
            self.add_annotation(db, holder, annotation, &format_macro);
        }
    }
}

impl RsFormatMacroAnnotator {
    fn add_annotation(
        &self,
        db: &RoverDb,
        holder: &mut AnnotationHolder,
        error: &ErrorAnnotation,
        _call: &PsiNode<RsMacroCall>,
    ) {
        match &error.diagnostic {
            Some(diagnostic) => add_to_holder(db, holder, diagnostic, Vec::new()),
            None => holder
                .new_annotation(HighlightSeverity::Error, error.error.clone())
                .range(error.range)
                .create(),
        }
    }

    fn annotate_missing_format_string(
        &self,
        db: &RoverDb,
        call: &PsiNode<RsMacroCall>,
        macro_: &PsiNode<RsMacro>,
        macro_arguments: &[PsiNode<RsFormatMacroArg>],
        format_string_position: usize,
        holder: &mut AnnotationHolder,
    ) {
        let Some(macro_name) = macro_.name(db) else {
            return;
        };
        if macro_name == "panic" {
            return;
        }
        let (message, range) = match macro_arguments.get(format_string_position) {
            Some(format_string) => {
                if let Some(RsExpr::MacroExpr(_)) =
                    format_string.try_syntax_node(db).and_then(|it| it.expr())
                {
                    return;
                }
                (
                    "Format argument must be a string literal",
                    format_string.text_range(),
                )
            }
            None => {
                if matches!(macro_name.as_str(), "println" | "eprintln" | "writeln") {
                    return;
                }
                (
                    "Requires at least a format string argument",
                    call.text_range(),
                )
            }
        };
        let fix = AddFormatStringFix::new(call.clone(), format_string_position);
        holder
            .new_annotation(HighlightSeverity::Error, message)
            .range(range)
            .with_fix(Box::new(fix))
            .create();
    }
}
