//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/generate/GenerateAccessorHandler.kt

use rover_core::psi::element::PsiNode;
use rover_core::types::Substitution;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsFunction, RsImplItem, RsStructItem};

use crate::framework::refactoring::RefactoringContext;
use crate::refactoring::generate::base_generate_handler::BaseGenerateHandler;
use crate::refactoring::generate::struct_member::StructMember;

/// A [`BaseGenerateHandler`] generating accessors for the private fields of a struct with named
/// fields. Implementors get their [`BaseGenerateHandler`] implementation from the blanket impl,
/// so they must not implement it themselves; `dialog_title` is declared here.
pub trait GenerateAccessorHandler {
    fn dialog_title(&self) -> &str;

    /// Return the method name of an accessor for the given field.
    fn method_name(&self, member: &StructMember) -> String;

    fn generate_accessors(
        &self,
        ctx: &mut RefactoringContext<'_>,
        struct_: &PsiNode<RsStructItem>,
        impl_block: Option<&PsiNode<RsImplItem>>,
        chosen_fields: &[StructMember],
        substitution: &Substitution,
    ) -> Option<Vec<PsiNode<RsFunction>>>;
}

impl<T: GenerateAccessorHandler> BaseGenerateHandler for T {
    fn dialog_title(&self) -> &str {
        GenerateAccessorHandler::dialog_title(self)
    }

    fn is_struct_valid(&self, db: &RoverDb, struct_: &PsiNode<RsStructItem>) -> bool {
        todo!()
    }

    fn is_field_valid(
        &self,
        db: &RoverDb,
        member: &StructMember,
        impl_: Option<&PsiNode<RsImplItem>>,
    ) -> bool {
        todo!()
    }

    fn perform_refactoring(
        &self,
        ctx: &mut RefactoringContext<'_>,
        struct_: &PsiNode<RsStructItem>,
        impl_block: Option<&PsiNode<RsImplItem>>,
        chosen_fields: &[StructMember],
        substitution: &Substitution,
    ) {
        todo!()
    }
}
