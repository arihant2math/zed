//! Completion of the variants of the references at the caret, IntelliJ's
//! `LegacyCompletionContributor` together with `FileReferenceCompletionImpl`.

use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::resolve::ref_::{FileReference, RsLitExprReference, RsLitExprReferenceContributor};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsLitExpr;

use crate::framework::completion::{
    CompletionContributor, CompletionParameters, CompletionResultSet, CompletionType, LookupElement,
};

/// Adds the completion variants of the references containing the caret, each matched against
/// the text of its reference before the caret.
#[derive(Debug, Clone, Copy, Default)]
pub struct LegacyCompletionContributor;

impl CompletionContributor for LegacyCompletionContributor {
    fn fill_completion_variants(
        &self,
        db: &RoverDb,
        parameters: &CompletionParameters,
        result: &mut CompletionResultSet,
    ) {
        if parameters.completion_type != CompletionType::Basic {
            return;
        }
        let Some(literal) = parameters
            .position
            .parent()
            .map(|parent| PsiNode::new(RsNode::from(parent)))
            .and_then(|node| node.cast::<RsLitExpr>())
        else {
            return;
        };
        let element_start = literal.syntax(db).text_range().start();
        let Some(offset_in_element) = parameters.offset.checked_sub(element_start) else {
            return;
        };
        let element_text = literal.text(db);
        for reference in RsLitExprReferenceContributor::get_references(db, &literal) {
            let RsLitExprReference::File(reference) = reference else {
                continue;
            };
            let range = reference.range_in_element;
            if !range.contains_inclusive(offset_in_element) {
                continue;
            }
            let Some(prefix) =
                element_text.get(usize::from(range.start())..usize::from(offset_in_element))
            else {
                continue;
            };
            let mut result = result.with_prefix_matcher(prefix);
            result.add_all_elements(file_reference_variants(db, &reference));
        }
    }
}

/// The lookup items of the files and directories a file reference can be completed to.
fn file_reference_variants(db: &RoverDb, reference: &FileReference) -> Vec<LookupElement> {
    reference
        .variants(db)
        .into_iter()
        .map(|item| LookupElement::create(item.name()))
        .collect()
}
