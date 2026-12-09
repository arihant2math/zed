//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/suggested/RsSuggestedRefactoringAvailability.kt

use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsFunction;

use crate::framework::suggested_refactoring::{
    Signature, SuggestedRefactoringAvailability, SuggestedRefactoringData,
    SuggestedRefactoringState, SuggestedRefactoringSupport,
};
use crate::refactoring::suggested::RsSuggestedRefactoringSupport;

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
        todo!()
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
        todo!()
    }

    fn should_suppress_refactoring_for_declaration(
        &self,
        db: &RoverDb,
        state: &SuggestedRefactoringState,
    ) -> bool {
        todo!()
    }
}

/// Finds if any parameter with a simple identifier was renamed.
fn has_name_changes(old_signature: &Signature, new_signature: &Signature) -> bool {
    todo!()
}
