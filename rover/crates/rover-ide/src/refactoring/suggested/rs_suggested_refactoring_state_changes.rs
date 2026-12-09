//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/suggested/RsSuggestedRefactoringStateChanges.kt

use std::any::Any;

use rover_base::text::TextRange;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_db::RoverDb;

use crate::framework::suggested_refactoring::{
    ParameterAdditionalData, Signature, SignatureAdditionalData, SuggestedRefactoringState,
    SuggestedRefactoringStateChanges, SuggestedRefactoringSupport,
};
use crate::refactoring::suggested::RsSuggestedRefactoringSupport;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RsSignatureAdditionalData {
    pub is_function: bool,
}

impl SignatureAdditionalData for RsSignatureAdditionalData {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn eq_dyn(&self, other: &dyn SignatureAdditionalData) -> bool {
        other
            .as_any()
            .downcast_ref::<RsSignatureAdditionalData>()
            .is_some_and(|other| self == other)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RsParameterAdditionalData {
    pub is_pat_ident: bool,
}

impl ParameterAdditionalData for RsParameterAdditionalData {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn eq_dyn(&self, other: &dyn ParameterAdditionalData) -> bool {
        other
            .as_any()
            .downcast_ref::<RsParameterAdditionalData>()
            .is_some_and(|other| self == other)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct RsSuggestedRefactoringStateChanges {
    support: RsSuggestedRefactoringSupport,
}

impl RsSuggestedRefactoringStateChanges {
    pub fn new(support: RsSuggestedRefactoringSupport) -> RsSuggestedRefactoringStateChanges {
        RsSuggestedRefactoringStateChanges { support }
    }
}

impl SuggestedRefactoringStateChanges for RsSuggestedRefactoringStateChanges {
    fn refactoring_support(&self) -> &dyn SuggestedRefactoringSupport {
        &self.support
    }

    fn parameter_marker_ranges(
        &self,
        db: &RoverDb,
        anchor: &PsiNode<RsNode>,
    ) -> Vec<Option<TextRange>> {
        todo!()
    }

    fn signature(
        &self,
        db: &RoverDb,
        anchor: &PsiNode<RsNode>,
        prev_state: Option<&SuggestedRefactoringState>,
    ) -> Option<Signature> {
        todo!()
    }
}
