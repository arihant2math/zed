//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/suggested/RsSuggestedRefactoringAvailability.kt

use rover_core::psi::element::{AnyRsNamedElement, FromPsiNode, PsiNode};
use rover_core::psi::ext::{RsNamedElement, RsPatBindingExt};
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsFunction, RsPatBinding};

use crate::framework::suggested_refactoring::{
    ParameterAdditionalData, Signature, SuggestedChangeSignatureData,
    SuggestedRefactoringAvailability, SuggestedRefactoringData, SuggestedRefactoringState,
    SuggestedRefactoringSupport, SuggestedRenameData,
};
use crate::refactoring::change_signature::RsChangeSignatureHandler;
use crate::refactoring::suggested::{RsParameterAdditionalData, RsSuggestedRefactoringSupport};

#[derive(Debug, Clone, Copy)]
pub struct RsSuggestedRefactoringAvailability {
    support: RsSuggestedRefactoringSupport,
}

impl RsSuggestedRefactoringAvailability {
    pub fn new(support: RsSuggestedRefactoringSupport) -> RsSuggestedRefactoringAvailability {
        RsSuggestedRefactoringAvailability { support }
    }

    fn has_complex_changes(
        &self,
        db: &RoverDb,
        function: &PsiNode<RsFunction>,
        old_signature: &Signature,
        new_signature: &Signature,
    ) -> bool {
        // Condition order is important here.
        // `has_type_changes` cannot be called if parameters were removed or added
        if self.has_parameter_added_removed_or_reordered(old_signature, new_signature) {
            return true;
        }

        // Type changes can only be observed by child method signatures.
        // `function.owner` is not used here on purpose, to avoid using resolve
        let is_trait_method = function.parent(db).is_some_and(|parent| {
            parent.kind() == SyntaxKind::MEMBERS
                && parent
                    .parent(db)
                    .is_some_and(|it| it.kind() == SyntaxKind::TRAIT_ITEM)
        });
        if is_trait_method && self.has_type_changes(old_signature, new_signature) {
            return true;
        }

        has_name_changes(old_signature, new_signature)
    }
}

impl SuggestedRefactoringAvailability for RsSuggestedRefactoringAvailability {
    fn refactoring_support(&self) -> &dyn SuggestedRefactoringSupport {
        &self.support
    }

    fn detect_available_refactoring(
        &self,
        db: &RoverDb,
        state: &SuggestedRefactoringState,
    ) -> Option<SuggestedRefactoringData> {
        let declaration = state.declaration(db)?;
        if let Some(function) = declaration.cast::<RsFunction>()
            && self.has_complex_changes(db, &function, &state.old_signature, &state.new_signature)
        {
            let name = function.name(db).map(String::from).unwrap_or_default();
            return SuggestedChangeSignatureData::create(db, state, name)
                .map(SuggestedRefactoringData::ChangeSignature);
        }
        AnyRsNamedElement::from_psi_node(declaration.clone())?;
        Some(SuggestedRefactoringData::Rename(SuggestedRenameData {
            declaration,
            old_name: state.old_signature.name.clone(),
        }))
    }

    fn should_suppress_refactoring_for_declaration(
        &self,
        db: &RoverDb,
        state: &SuggestedRefactoringState,
    ) -> bool {
        let Some(declaration) = state.declaration(db) else {
            return false;
        };
        match declaration.kind() {
            SyntaxKind::FUNCTION => {
                let Some(function) = state
                    .restored_declaration_copy(db)
                    .and_then(|it| it.cast::<RsFunction>())
                else {
                    return false;
                };
                !RsChangeSignatureHandler::is_change_signature_available(db, &function)
            }
            SyntaxKind::PAT_BINDING => {
                let Some(binding) = state
                    .restored_declaration_copy(db)
                    .and_then(|it| it.cast::<RsPatBinding>())
                else {
                    return false;
                };
                binding.is_reference_to_constant(db)
            }
            _ => false,
        }
    }
}

/// Finds if any parameter with a simple identifier was renamed.
fn has_name_changes(old_signature: &Signature, new_signature: &Signature) -> bool {
    new_signature.parameters.iter().any(|parameter| {
        let Some(old_param) = old_signature.parameter_by_id(parameter.id) else {
            return false;
        };
        let (Some(old_data), Some(new_data)) = (
            parameter_data(old_param.additional_data.as_deref()),
            parameter_data(parameter.additional_data.as_deref()),
        ) else {
            return false;
        };
        old_data.is_pat_ident && new_data.is_pat_ident && old_param.name != parameter.name
    })
}

fn parameter_data(
    data: Option<&dyn ParameterAdditionalData>,
) -> Option<&RsParameterAdditionalData> {
    data?.as_any().downcast_ref()
}
