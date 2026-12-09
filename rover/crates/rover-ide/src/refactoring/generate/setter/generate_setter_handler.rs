//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/generate/setter/GenerateSetterHandler.kt

use rover_core::psi::element::PsiNode;
use rover_core::types::Substitution;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsFunction, RsImplItem, RsStructItem};

use crate::framework::editor::Editor;
use crate::refactoring::generate::{
    BaseGenerateAction, BaseGenerateHandler, GenerateAccessorHandler, StructMember,
};

#[derive(Debug, Clone, Copy, Default)]
pub struct GenerateSetterAction;

impl BaseGenerateAction for GenerateSetterAction {
    fn handler(&self) -> Box<dyn BaseGenerateHandler> {
        Box::new(GenerateSetterHandler)
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct GenerateSetterHandler;

impl BaseGenerateHandler for GenerateSetterHandler {
    fn dialog_title(&self) -> &'static str {
        "Select Fields to Generate Setters"
    }

    fn perform_refactoring(
        &self,
        db: &RoverDb,
        struct_: &PsiNode<RsStructItem>,
        impl_block: Option<&PsiNode<RsImplItem>>,
        chosen_fields: &[StructMember],
        substitution: &Substitution,
        editor: &mut Editor,
    ) {
        todo!()
    }
}

impl GenerateAccessorHandler for GenerateSetterHandler {
    fn generate_accessors(
        &self,
        db: &RoverDb,
        struct_: &PsiNode<RsStructItem>,
        impl_block: Option<&PsiNode<RsImplItem>>,
        chosen_fields: &[StructMember],
        substitution: &Substitution,
        editor: &mut Editor,
    ) -> Option<Vec<RsFunction>> {
        todo!()
    }

    fn method_name(&self, member: &StructMember) -> String {
        format!("set_{}", member.argument_identifier)
    }
}
