//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/generate/setter/GenerateSetterHandler.kt

use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::RsNamedElement;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::types::Substitution;
use rover_syntax::generated::nodes::{RsFunction, RsImplItem, RsStructItem};

use crate::framework::refactoring::RefactoringContext;
use crate::refactoring::generate::{
    BaseGenerateAction, BaseGenerateHandler, GenerateAccessorHandler, StructMember,
    insert_accessors,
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
        _substitution: &Substitution,
    ) -> Option<Vec<PsiNode<RsFunction>>> {
        let db = ctx.db;
        let struct_name = struct_.name(db)?;
        let psi_factory = RsPsiFactory::new();
        let impl_ =
            self.get_or_create_impl_block(ctx, impl_block, &psi_factory, &struct_name, struct_);

        let accessors: Vec<RsFunction> = chosen_fields
            .iter()
            .map(|member| {
                let field_name = &member.argument_identifier;
                let type_str = &member.type_reference_text;
                let signature = format!(
                    "pub fn {}(&mut self, {field_name}: {type_str})",
                    self.method_name(member)
                );
                let body = format!("self.{field_name} = {field_name};");
                psi_factory.create_trait_method_member(&format!("{signature} {{\n{body}\n}}"))
            })
            .collect();
        insert_accessors(ctx, &impl_, &accessors, &psi_factory)
    }

    fn method_name(&self, member: &StructMember) -> String {
        format!("set_{}", member.argument_identifier)
    }
}
