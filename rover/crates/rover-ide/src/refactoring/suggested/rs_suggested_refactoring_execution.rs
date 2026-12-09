//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/suggested/RsSuggestedRefactoringExecution.kt

use std::any::Any;

use rover_db::RoverDb;

use crate::framework::suggested_refactoring::{
    NewParameterValue, SuggestedChangeSignatureData, SuggestedRefactoringExecution,
    SuggestedRefactoringSupport,
};
use crate::refactoring::suggested::RsSuggestedRefactoringSupport;

#[derive(Debug, Clone, Copy)]
pub struct RsSuggestedRefactoringExecution {
    support: RsSuggestedRefactoringSupport,
}

impl RsSuggestedRefactoringExecution {
    pub fn new(support: RsSuggestedRefactoringSupport) -> RsSuggestedRefactoringExecution {
        RsSuggestedRefactoringExecution { support }
    }
}

impl SuggestedRefactoringExecution for RsSuggestedRefactoringExecution {
    fn refactoring_support(&self) -> &dyn SuggestedRefactoringSupport {
        &self.support
    }

    fn prepare_change_signature(
        &self,
        db: &RoverDb,
        data: &SuggestedChangeSignatureData,
    ) -> Option<Box<dyn Any>> {
        todo!()
    }

    fn perform_change_signature(
        &self,
        db: &RoverDb,
        data: &SuggestedChangeSignatureData,
        new_parameter_values: &[NewParameterValue],
        prepared_data: Option<&dyn Any>,
    ) {
        todo!()
    }
}
