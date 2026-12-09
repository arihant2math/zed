//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/generate/constructor/GenerateConstructorHandler.kt

use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::psi::element::PsiNode;
use rover_core::types::Substitution;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsFunction, RsImplItem, RsStructItem};

use crate::framework::editor::Editor;
use crate::refactoring::generate::{BaseGenerateAction, BaseGenerateHandler, StructMember};

#[derive(Debug, Clone, Copy, Default)]
pub struct GenerateConstructorAction;

impl BaseGenerateAction for GenerateConstructorAction {
    fn handler(&self) -> Box<dyn BaseGenerateHandler> {
        Box::new(GenerateConstructorHandler)
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct GenerateConstructorHandler;

impl BaseGenerateHandler for GenerateConstructorHandler {
    fn dialog_title(&self) -> &'static str {
        "Select constructor parameters"
    }

    fn allow_empty_selection(&self) -> bool {
        true
    }

    fn is_impl_block_valid(&self, db: &RoverDb, impl_: &PsiNode<RsImplItem>) -> bool {
        todo!()
    }

    fn allow_empty_fields(&self) -> bool {
        true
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

impl GenerateConstructorHandler {
    fn create_constructor(
        &self,
        db: &RoverDb,
        struct_item: &PsiNode<RsStructItem>,
        selected_fields: &[StructMember],
        psi_factory: &RsPsiFactory,
        substitution: &Substitution,
    ) -> RsFunction {
        todo!()
    }

    fn generate_body(
        &self,
        db: &RoverDb,
        struct_item: &PsiNode<RsStructItem>,
        selected_fields: &[StructMember],
        substitution: &Substitution,
    ) -> String {
        todo!()
    }
}

fn is_suitable_for_constructor(db: &RoverDb, impl_: &PsiNode<RsImplItem>) -> bool {
    todo!()
}
