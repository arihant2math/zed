//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsPartialMacroArgumentCompletionProvider.kt

use rover_base::openapiext::Testmark;
use rover_base::text::TextSize;
use rover_core::lang_core::DbPsiPattern;
use rover_core::macros::decl::{FragmentKind, MacroGraphWalker};
use rover_core::macros::macro_expansion::{MacroExpansionContext, MacroExpansionRsMacroCallExt};
use rover_core::macros::macro_expansion_manager::{MacroExpansionMode, macro_expansion_manager};
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{RsMacroCallExt, RsMacroDefinitionBaseExt, RsPossibleMacroCallExt};
use rover_core::psi::rs_code_fragment::RsCodeFragment;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsMacroArgument, RsMacroCall};
use rover_syntax::pattern::{ProcessingContext, psi_element, psi_element_of};
use rustc_hash::FxHashSet;

use crate::completion::rs_completion_contributor::rerun_completion;
use crate::completion::rs_completion_provider::RsCompletionProvider;
use crate::framework::completion::{CompletionParameters, CompletionProvider, CompletionResultSet};

/// Provides completion inside a macro argument (e.g. `foo!(/*caret*/)`) if the macro is NOT
/// expanded successfully: the argument is parsed as the code fragments the macro could match
/// at the caret, and completion is rerun in them. If the macro is expanded successfully,
/// [`RsFullMacroArgumentCompletionProvider`] is used.
///
/// [`RsFullMacroArgumentCompletionProvider`]: crate::completion::RsFullMacroArgumentCompletionProvider
#[derive(Debug, Clone, Copy, Default)]
pub struct RsPartialMacroArgumentCompletionProvider;

impl CompletionProvider for RsPartialMacroArgumentCompletionProvider {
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
        let Some(macro_call) = PsiNode::new(RsNode::from(parent))
            .ancestor_or_self::<PsiNode<RsMacroArgument>>(db)
            .and_then(|argument| argument.ancestor_strict::<PsiNode<RsMacroCall>>(db))
        else {
            return;
        };

        let is_new_expansion = matches!(
            macro_expansion_manager(db).macro_expansion_mode(db),
            MacroExpansionMode::New { .. }
        );
        let condition = macro_call.expansion(db).is_some()
            && is_new_expansion
            && !matches!(
                macro_call.expansion_context(db),
                MacroExpansionContext::Expr | MacroExpansionContext::Stmt
            );
        if condition {
            return;
        }

        let Some(body_text_range) = macro_call.body_text_range(db) else {
            return;
        };
        let Some(macro_call_body) = macro_call.macro_body(db) else {
            return;
        };
        let Some(graph) = macro_call
            .resolve_to_macro(db)
            .and_then(|macro_| macro_.graph(db))
        else {
            return;
        };
        let Some(offset_in_argument) = parameters.offset.checked_sub(body_text_range.start())
        else {
            return;
        };

        RsPartialMacroArgumentCompletionProviderTestmarks::TOUCHED.hit();

        let walker = MacroGraphWalker::new(&graph, &macro_call_body, u32::from(offset_in_argument));
        let fragment_descriptors = walker.run();
        if fragment_descriptors.is_empty() {
            return;
        }
        let Some(context) = AnyRsElement::from_psi_node(macro_call.psi()) else {
            return;
        };
        let mut used_kinds = FxHashSet::default();

        for descriptor in fragment_descriptors {
            if used_kinds.contains(&descriptor.kind) {
                continue;
            }

            let text = &descriptor.fragment_text;
            let code_fragment = match descriptor.kind {
                FragmentKind::Expr | FragmentKind::Expr2021 | FragmentKind::Path => {
                    RsCodeFragment::new_expression(text, context.clone(), None)
                }
                FragmentKind::Stmt => RsCodeFragment::new_statement(text, context.clone()),
                FragmentKind::Ty => RsCodeFragment::new_type_reference(text, context.clone(), None),
                _ => continue,
            };

            let Ok(caret_offset) = u32::try_from(descriptor.caret_offset_in_fragment) else {
                continue;
            };
            add_completions(
                db,
                parameters,
                &code_fragment,
                TextSize::new(caret_offset),
                result,
            );
            used_kinds.insert(descriptor.kind);
        }
    }
}

fn add_completions(
    db: &RoverDb,
    parameters: &CompletionParameters,
    fragment: &RsCodeFragment,
    offset: TextSize,
    result: &mut CompletionResultSet,
) {
    let Some(element) = fragment.root().token_at_offset(offset).right_biased() else {
        return;
    };
    let fragment_parameters = CompletionParameters {
        position: element,
        offset,
        ..parameters.clone()
    };
    rerun_completion(db, &fragment_parameters, result);
}

impl RsCompletionProvider for RsPartialMacroArgumentCompletionProvider {
    fn element_pattern(&self) -> DbPsiPattern {
        psi_element()
            .inside(psi_element_of::<RsMacroArgument>())
            .into()
    }
}

#[derive(Debug, Clone, Copy)]
pub struct RsPartialMacroArgumentCompletionProviderTestmarks;

impl RsPartialMacroArgumentCompletionProviderTestmarks {
    pub const TOUCHED: Testmark =
        Testmark::new("RsPartialMacroArgumentCompletionProviderTestmarks.Touched");
}
