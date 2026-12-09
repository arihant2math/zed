//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/generate/getter/GenerateGetterHandler.kt

use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::types::Substitution;
use rover_core::types::ty::Ty;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsFunction, RsImplItem, RsStructItem};

use crate::framework::editor::Editor;
use crate::refactoring::generate::{
    BaseGenerateAction, BaseGenerateHandler, GenerateAccessorHandler, StructMember,
};

#[derive(Debug, Clone, Copy, Default)]
pub struct GenerateGetterAction {
    handler: GenerateGetterHandler,
}

impl BaseGenerateAction for GenerateGetterAction {
    fn handler(&self) -> &dyn BaseGenerateHandler {
        &self.handler
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct GenerateGetterHandler;

impl BaseGenerateHandler for GenerateGetterHandler {
    fn dialog_title(&self) -> &str {
        "Select Fields to Generate Getters"
    }
}

impl GenerateAccessorHandler for GenerateGetterHandler {
    fn method_name(&self, member: &StructMember) -> String {
        member.argument_identifier.clone()
    }

    fn generate_accessors(
        &self,
        db: &RoverDb,
        struct_: &PsiNode<RsStructItem>,
        impl_block: Option<&PsiNode<RsImplItem>>,
        chosen_fields: &[StructMember],
        substitution: &Substitution,
        editor: &mut Editor,
    ) -> Option<Vec<PsiNode<RsFunction>>> {
        todo!()
    }
}

fn get_borrow_and_type(
    db: &RoverDb,
    type_: &Ty,
    type_reference_text: &str,
    context: &PsiNode<RsNode>,
) -> (String, String) {
    todo!()
}
