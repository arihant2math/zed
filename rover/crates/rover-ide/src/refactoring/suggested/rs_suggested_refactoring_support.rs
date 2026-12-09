//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/suggested/RsSuggestedRefactoringSupport.kt

use rover_base::text::TextRange;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::psi::rs_file::RsFileBase;
use rover_db::RoverDb;
use unicode_ident::{is_xid_continue, is_xid_start};

use crate::framework::suggested_refactoring::{
    SuggestedRefactoringAvailability, SuggestedRefactoringExecution,
    SuggestedRefactoringStateChanges, SuggestedRefactoringSupport,
};
use crate::refactoring::suggested::{
    RsSuggestedRefactoringAvailability, RsSuggestedRefactoringExecution,
    RsSuggestedRefactoringStateChanges,
};

#[derive(Debug, Clone, Copy, Default)]
pub struct RsSuggestedRefactoringSupport;

impl SuggestedRefactoringSupport for RsSuggestedRefactoringSupport {
    fn availability(&self) -> Box<dyn SuggestedRefactoringAvailability> {
        Box::new(RsSuggestedRefactoringAvailability::new(*self))
    }

    fn execution(&self) -> Box<dyn SuggestedRefactoringExecution> {
        Box::new(RsSuggestedRefactoringExecution::new(*self))
    }

    fn state_changes(&self) -> Box<dyn SuggestedRefactoringStateChanges> {
        Box::new(RsSuggestedRefactoringStateChanges::new(*self))
    }

    fn imports_range(&self, _db: &RoverDb, _file: &RsFileBase) -> Option<TextRange> {
        None
    }

    fn is_anchor(&self, db: &RoverDb, element: &PsiNode<RsNode>) -> bool {
        todo!()
    }

    fn is_identifier_part(&self, c: char) -> bool {
        is_xid_start(c)
    }

    fn is_identifier_start(&self, c: char) -> bool {
        is_xid_continue(c)
    }

    fn name_range(&self, db: &RoverDb, anchor: &PsiNode<RsNode>) -> Option<TextRange> {
        todo!()
    }

    fn signature_range(&self, db: &RoverDb, anchor: &PsiNode<RsNode>) -> Option<TextRange> {
        todo!()
    }
}
