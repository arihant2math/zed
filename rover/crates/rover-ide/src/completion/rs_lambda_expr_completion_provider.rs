//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsLambdaExprCompletionProvider.kt

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use rover_base::openapiext::is_unit_test_mode;
use rover_base::text::TextSize;
use rover_core::lang_core::DbPsiPattern;
use rover_core::psi::completion_utils::safe_get_original_or_self;
use rover_core::psi::element::{PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::PsiElementSyntaxElementExt;
use rover_core::resolve::ImplLookup;
use rover_core::types::ExtensionsRsElementExt;
use rover_core::types::extensions::ExtensionsRsExprExt;
use rover_core::types::ty::{Ty, TyKind, TyTypeParameter, TypeParameter};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsExpr, RsLambdaExpr, RsPatIdent, RsPathExpr};
use rover_syntax::pattern::{ProcessingContext, psi_element, psi_element_of};
use rover_syntax::red::{Direction, SyntaxElement};
use rustc_hash::FxHashSet;

use crate::completion::lookup_elements::{
    LookupElementsInsertionContextExt, LookupElementsLookupElementExt,
};
use crate::completion::rs_completion_provider::RsCompletionProvider;
use crate::completion::rs_lookup_element::KeywordKind;
use crate::framework::completion::{
    CompletionParameters, CompletionProvider, CompletionResultSet, InsertionContext, LookupElement,
};
use crate::framework::editor::{RangeMarkerId, TemplateResult};
use crate::refactoring::rs_name_suggestions::RsNameSuggestionsTyExt;
use crate::utils::template::EditorExtExt;

/// Completes a closure `|a, b| {}` with parameters suggested from the expected function type.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsLambdaExprCompletionProvider;

impl CompletionProvider for RsLambdaExprCompletionProvider {
    fn add_completion_variants(
        &self,
        db: &RoverDb,
        parameters: &CompletionParameters,
        _context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        let Some(parent) = parameters.position.parent() else {
            return;
        };
        let element = safe_get_original_or_self(db, &PsiNode::new(RsNode::from(parent)));
        let Some(expr) = element.ancestor_or_self::<PsiNode<RsExpr>>(db) else {
            return;
        };
        let Some(expr_expected_type) = expr.expected_type(db) else {
            return;
        };
        let lookup = match expr_expected_type.kind() {
            TyKind::TypeParameter(TyTypeParameter {
                parameter: TypeParameter::Named(parameter),
                ..
            }) => parameter.impl_lookup(db),
            _ => expr.impl_lookup(db),
        };
        let Some(param_types) = param_types(&lookup, &expr_expected_type) else {
            return;
        };

        let params = suggested_params(db, &param_types, &expr);
        let preceded_by_or = expr
            .syntax(db)
            .siblings_with_tokens(Direction::Prev)
            .skip(1)
            .find(|sibling| sibling.kind() != SyntaxKind::ERROR.raw())
            .is_some_and(|sibling| sibling.kind() == SyntaxKind::OR.raw());
        let start = if preceded_by_or { "" } else { "|" };
        let text = format!("{start}{params}| {{}}");

        result.add_element(
            LookupElement::create(text)
                .bold()
                .with_presentable_text("|| {}")
                .with_insert_handler(|context: &mut InsertionContext<'_>, _: &LookupElement| {
                    handle_insert(context)
                })
                .to_keyword_element(KeywordKind::LambdaExpr),
        );
    }
}

impl RsCompletionProvider for RsLambdaExprCompletionProvider {
    fn element_pattern(&self) -> DbPsiPattern {
        psi_element()
            .with_super_parent(2, psi_element_of::<RsPathExpr>())
            .into()
    }
}

/// Runs a template over the parameters and the body of the inserted closure.
fn handle_insert(context: &mut InsertionContext<'_>) {
    let db = context.db;
    if context.commit_document().is_err() {
        return;
    }
    let Some(lambda) = context.get_element_of_type::<PsiNode<RsLambdaExpr>>(false) else {
        return;
    };
    let pats = lambda.descendants_of_type::<PsiNode<RsPatIdent>>(db);
    let lambda_marker = context.editor.create_range_marker(lambda.text_range());

    let finished = Arc::new(AtomicBool::new(false));
    if let Some(mut template) = context.editor.new_template_builder(db, &lambda) {
        for pat in &pats {
            template.replace_element(db, pat, None);
        }
        if let Some(expr) = lambda.syntax_node(db).expr() {
            template.replace_element(db, &PsiNode::new(expr), None);
        }
        let finished = finished.clone();
        template.run_inline_with_on_finish(db, move || finished.store(true, Ordering::Release));
    }

    if is_unit_test_mode() && pats.len() < 2 {
        context.editor.finish_template(TemplateResult::Finished);
    }

    if finished.load(Ordering::Acquire) && context.commit_document().is_ok() {
        move_caret_into_empty_body(context, lambda_marker);
    }
    context.editor.dispose_range_marker(lambda_marker);
}

/// Moves the caret into the braces of the body of the lambda that was at `lambda_marker`, if
/// they are empty.
fn move_caret_into_empty_body(context: &mut InsertionContext<'_>, lambda_marker: RangeMarkerId) {
    let db = context.db;
    let Some(range) = context.editor.marker_range(lambda_marker) else {
        return;
    };
    let Some(root) = db.rust_syntax(context.editor.file_id()) else {
        return;
    };
    let covering = match root.covering_element(range) {
        SyntaxElement::Node(node) => node,
        SyntaxElement::Token(token) => {
            let Some(parent) = token.parent() else {
                return;
            };
            parent
        }
    };
    let Some(lambda) = covering
        .ancestors()
        .find(|node| node.text_range() == range && RsLambdaExpr::can_cast(node.kind()))
        .and_then(RsLambdaExpr::cast)
    else {
        return;
    };
    let Some(RsExpr::BlockExpr(block_expr)) = lambda.expr() else {
        return;
    };
    let Some(block) = block_expr.block() else {
        return;
    };
    let (Some(lbrace), Some(rbrace)) = (block.lbrace(), block.rbrace()) else {
        return;
    };
    let next = SyntaxElement::from(lbrace.clone()).get_next_non_whitespace_sibling();
    if next != Some(SyntaxElement::from(rbrace)) {
        return;
    }
    context
        .editor
        .move_caret_to_offset(lbrace.text_range().start() + TextSize::new(1));
}

fn param_types(lookup: &ImplLookup<'_>, expected_ty: &Ty) -> Option<Vec<Ty>> {
    let function = lookup.as_ty_function(expected_ty)?.value;
    match function.kind() {
        TyKind::FunctionDef(it) => Some(it.fn_sig.param_types.clone()),
        TyKind::FunctionPointer(it) => Some(it.fn_sig.param_types.clone()),
        TyKind::Closure(it) => Some(it.fn_sig.param_types.clone()),
        _ => None,
    }
}

fn suggested_params(db: &RoverDb, param_types: &[Ty], context_expr: &PsiNode<RsExpr>) -> String {
    let mut already_given_names = FxHashSet::default();
    let mut names = Vec::with_capacity(param_types.len());
    for ty in param_types {
        let name = ty
            .suggested_names(db, context_expr, &already_given_names)
            .default;
        already_given_names.insert(name.clone());
        names.push(name);
    }
    names.join(", ")
}
