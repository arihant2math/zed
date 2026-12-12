//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/annotator/RsHighlightingMutableAnnotator.kt

use rover_base::colors::RsColor;
use rover_base::text::TextRange;
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{RsPatBindingExt, RsPathExt, RsReferenceElement, RsSelfParameterExt};
use rover_core::types::ExtensionsRsPatBindingExt;
use rover_core::types::ty::TyKind;
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsPatBinding, RsPath, RsSelfParameter, RsValueParameter};
use rover_syntax::red::SyntaxElement;

use crate::annotator::annotation_session_ex::AnnotationSessionExAnnotationHolderExt;
use crate::annotator::annotator_base::AnnotatorBase;
use crate::framework::annotator::{AnnotationHolder, HighlightSeverity};

const MUTABLE_HIGHLIGHTING: HighlightSeverity = HighlightSeverity::Information;

/// Highlights mutable bindings, parameters and `self` parameters, at their declarations and at
/// paths resolving to them.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsHighlightingMutableAnnotator;

impl AnnotatorBase for RsHighlightingMutableAnnotator {
    const NAME: &'static str = "RsHighlightingMutableAnnotator";

    fn annotate_internal(
        &self,
        db: &RoverDb,
        element: &SyntaxElement,
        holder: &mut AnnotationHolder,
    ) {
        if holder.is_batch_mode() {
            return;
        }
        let Some(node) = element.as_node() else {
            return;
        };
        let element = PsiNode::new(RsNode::from(node.clone()));
        let reference = match SyntaxKind::from_raw(element.raw_kind()) {
            Some(SyntaxKind::PATH) => {
                let Some(path) = element.cast::<RsPath>() else {
                    return;
                };
                // Only paths of a single segment refer to bindings and `self` parameters
                if path.path(db).is_some() || path.has_colon_colon(db) {
                    return;
                }
                let Some(resolved) = path
                    .reference(db)
                    .and_then(|reference| reference.resolve(db))
                else {
                    return;
                };
                resolved
            }
            Some(SyntaxKind::SELF_PARAMETER | SyntaxKind::PAT_BINDING) => {
                let Some(reference) = AnyRsElement::from_psi_node(element.clone()) else {
                    return;
                };
                reference
            }
            _ => return,
        };
        distinct_annotation(db, &element, &reference, holder);
    }
}

fn annotation_for(db: &RoverDb, reference: &AnyRsElement) -> Option<RsColor> {
    match reference {
        AnyRsElement::SelfParameter(_) => Some(RsColor::MutParameter),
        AnyRsElement::PatBinding(binding) => {
            if binding
                .ancestor_strict::<PsiNode<RsValueParameter>>(db)
                .is_some()
            {
                Some(RsColor::MutParameter)
            } else {
                Some(RsColor::MutBinding)
            }
        }
        _ => None,
    }
}

fn distinct_annotation(
    db: &RoverDb,
    element: &PsiNode<RsNode>,
    reference: &AnyRsElement,
    holder: &mut AnnotationHolder,
) {
    if !holder
        .own_crate_code_status_cache()
        .exists_after_expansion(db, element)
    {
        return;
    }
    let Some(color) = annotation_for(db, reference) else {
        return;
    };
    if !is_mut(db, reference) {
        return;
    }
    let Some(range) = part_to_highlight(db, element) else {
        return;
    };
    holder
        .new_silent_annotation(MUTABLE_HIGHLIGHTING)
        .range(range)
        .text_attributes(color)
        .create();
}

fn part_to_highlight(db: &RoverDb, element: &PsiNode<RsNode>) -> Option<TextRange> {
    match SyntaxKind::from_raw(element.raw_kind())? {
        SyntaxKind::SELF_PARAMETER => element
            .cast::<RsSelfParameter>()?
            .syntax_node(db)
            .self_()
            .map(|token| token.text_range()),
        SyntaxKind::PAT_BINDING => element
            .cast::<RsPatBinding>()?
            .syntax_node(db)
            .identifier()
            .map(|token| token.text_range()),
        _ => Some(element.text_range()),
    }
}

fn is_mut(db: &RoverDb, element: &AnyRsElement) -> bool {
    match element {
        AnyRsElement::PatBinding(binding) => {
            binding.mutability(db).is_mut()
                || matches!(
                    binding.type_(db).kind(),
                    TyKind::Reference(reference) if reference.mutability.is_mut()
                )
        }
        AnyRsElement::SelfParameter(parameter) => parameter.mutability(db).is_mut(),
        _ => false,
    }
}
