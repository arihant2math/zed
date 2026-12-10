//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/generate/getter/GenerateGetterHandler.kt

use rover_core::psi::element::{PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{RsFieldDecl, RsNamedElement};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::resolve::KnownItemsRsElementExt;
use rover_core::types::Substitution;
use rover_core::types::extensions::{ExtensionsRsElementExt, ExtensionsRsTypeReferenceExt};
use rover_core::types::infer::FoldExt;
use rover_core::types::ty::{Ty, TyKind};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsFunction, RsImplItem, RsStructItem};

use crate::framework::refactoring::RefactoringContext;
use crate::refactoring::generate::{
    BaseGenerateAction, BaseGenerateHandler, GenerateAccessorHandler, StructMember,
    insert_accessors,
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

impl GenerateAccessorHandler for GenerateGetterHandler {
    fn dialog_title(&self) -> &str {
        "Select Fields to Generate Getters"
    }

    fn method_name(&self, member: &StructMember) -> String {
        member.argument_identifier.clone()
    }

    fn generate_accessors(
        &self,
        ctx: &mut RefactoringContext<'_>,
        struct_: &PsiNode<RsStructItem>,
        impl_block: Option<&PsiNode<RsImplItem>>,
        chosen_fields: &[StructMember],
        substitution: &Substitution,
    ) -> Option<Vec<PsiNode<RsFunction>>> {
        let db = ctx.db;
        let struct_name = struct_.name(db)?;
        let psi_factory = RsPsiFactory::new();
        let impl_ =
            self.get_or_create_impl_block(ctx, impl_block, &psi_factory, &struct_name, struct_);

        let accessors: Vec<RsFunction> = chosen_fields
            .iter()
            .filter_map(|member| {
                let field_name = &member.argument_identifier;
                let type_ref = member.field.type_reference(db)?;
                let field_type = type_ref.raw_type(db).substitute(substitution);

                let (borrow, type_str) = get_borrow_and_type(
                    db,
                    &field_type,
                    &member.type_reference_text,
                    &member.field.psi(),
                );
                let fn_signature = format!("pub fn {field_name}(&self) -> {borrow}{type_str}");
                let fn_body = format!("{borrow}self.{field_name}");
                Some(
                    psi_factory
                        .create_trait_method_member(&format!("{fn_signature} {{\n{fn_body}\n}}")),
                )
            })
            .collect();
        insert_accessors(ctx, &impl_, &accessors, &psi_factory)
    }
}

fn get_borrow_and_type(
    db: &RoverDb,
    type_: &Ty,
    type_reference_text: &str,
    context: &PsiNode<RsNode>,
) -> (String, String) {
    let by_value = || (String::new(), type_reference_text.to_owned());
    let by_reference = || ("&".to_owned(), type_reference_text.to_owned());
    let lookup = || context.impl_lookup(db);
    match type_.kind() {
        _ if type_.is_primitive() => by_value(),
        TyKind::Adt(adt) => {
            if Some(&adt.item) == adt.item.known_items(db).string(db).as_ref() {
                ("&".to_owned(), "str".to_owned())
            } else if !type_.is_moves_by_default(&lookup()) {
                by_value()
            } else {
                by_reference()
            }
        }
        _ if !type_.is_moves_by_default(&lookup()) => by_value(),
        _ => by_reference(),
    }
}
