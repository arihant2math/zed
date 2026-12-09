//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/navigation/goto/RsTypeDeclarationProvider.kt

use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiElement};
use rover_core::psi::ext::RsTypeDeclarationElement;
use rover_core::psi::ext::{RsAbstractableExt, RsAbstractableOwner, RsSelfParameterExt};
use rover_core::types::ExtensionsRsPatBindingExt;
use rover_core::types::ExtensionsRsTypeReferenceExt;
use rover_core::types::ty::{Ty, TyKind, TypeParameter};
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsConstant, RsFunction, RsNamedFieldDecl, RsPatBinding, RsSelfParameter,
};

/// "Go to type declaration": from a function, field, constant, binding or `self` parameter
/// to the declaration of the base type of its type.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsTypeDeclarationProvider;

impl RsTypeDeclarationProvider {
    pub fn get_symbol_type_declarations(
        &self,
        db: &RoverDb,
        element: &AnyRsElement,
    ) -> Option<Vec<AnyRsElement>> {
        let psi = element.psi();
        let ty = match psi.kind() {
            SyntaxKind::FUNCTION => {
                let function = psi.cast::<RsFunction>()?;
                function
                    .ret_type(db)?
                    .type_reference(db)
                    .map(|type_reference| type_reference.norm_type(db))
            }
            SyntaxKind::NAMED_FIELD_DECL => {
                let field = psi.cast::<RsNamedFieldDecl>()?;
                field
                    .type_reference(db)
                    .map(|type_reference| type_reference.norm_type(db))
            }
            SyntaxKind::CONSTANT => {
                let constant = psi.cast::<RsConstant>()?;
                constant
                    .type_reference(db)
                    .map(|type_reference| type_reference.norm_type(db))
            }
            SyntaxKind::PAT_BINDING => {
                let binding = psi.cast::<RsPatBinding>()?;
                Some(binding.type_(db))
            }
            SyntaxKind::SELF_PARAMETER => {
                let parameter = psi.cast::<RsSelfParameter>()?;
                match parameter.parent_function(db).owner(db) {
                    RsAbstractableOwner::Trait(trait_) => Some(trait_.declared_type(db)),
                    RsAbstractableOwner::Impl { impl_, .. } => impl_
                        .type_reference(db)
                        .map(|type_reference| type_reference.norm_type(db)),
                    _ => None,
                }
            }
            _ => None,
        }?;

        let type_declaration = base_type_declaration(db, &ty)?;
        Some(vec![type_declaration])
    }
}

/// The declaration of the type with references, pointers, arrays and slices stripped.
fn base_type_declaration(_db: &RoverDb, ty: &Ty) -> Option<AnyRsElement> {
    let mut ty = ty;
    loop {
        let psi = match ty.kind() {
            TyKind::Adt(adt) => adt.item.psi(),
            TyKind::TraitObject(trait_object) => trait_object.traits.first()?.element.psi(),
            TyKind::TypeParameter(type_parameter) => match &type_parameter.parameter {
                TypeParameter::Named(parameter) => parameter.psi(),
                TypeParameter::Self_ => return None,
            },
            TyKind::Projection(projection) => projection.target.element.psi(),
            TyKind::Reference(reference) => {
                ty = &reference.referenced;
                continue;
            }
            TyKind::Pointer(pointer) => {
                ty = &pointer.referenced;
                continue;
            }
            TyKind::Array(array) => {
                ty = &array.base;
                continue;
            }
            TyKind::Slice(slice) => {
                ty = &slice.element_type;
                continue;
            }
            TyKind::Anon(anon) => anon.traits.first()?.element.psi(),
            _ => return None,
        };
        return AnyRsElement::from_psi_node(psi);
    }
}
