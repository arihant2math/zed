//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/generate/setter/GenerateSetterHandler.kt

use rover_core::psi::element::PsiNode;
use rover_core::types::Substitution;
use rover_syntax::generated::nodes::{RsFunction, RsImplItem, RsStructItem};

use crate::framework::refactoring::RefactoringContext;
use crate::refactoring::generate::{
    BaseGenerateAction, BaseGenerateHandler, GenerateAccessorHandler, StructMember,
};

#[derive(Debug, Clone, Copy, Default)]
pub struct GenerateSetterAction;

impl BaseGenerateAction for GenerateSetterAction {
    fn handler(&self) -> &dyn BaseGenerateHandler {
        &GenerateSetterHandler
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct GenerateSetterHandler;

impl GenerateAccessorHandler for GenerateSetterHandler {
    fn dialog_title(&self) -> &str {
        "Select Fields to Generate Setters"
    }

    fn generate_accessors(
        &self,
        ctx: &mut RefactoringContext<'_>,
        struct_: &PsiNode<RsStructItem>,
        impl_block: Option<&PsiNode<RsImplItem>>,
        chosen_fields: &[StructMember],
        substitution: &Substitution,
    ) -> Option<Vec<PsiNode<RsFunction>>> {
        todo!()
    }

    fn method_name(&self, member: &StructMember) -> String {
        format!("set_{}", member.argument_identifier)
    }
}
