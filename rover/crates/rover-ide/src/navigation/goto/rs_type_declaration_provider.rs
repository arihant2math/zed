//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/navigation/goto/RsTypeDeclarationProvider.kt

use rover_core::psi::element::AnyRsElement;
use rover_core::types::ty::Ty;
use rover_db::RoverDb;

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
        todo!()
    }
}

/// The declaration of the type with references, pointers, arrays and slices stripped.
fn base_type_declaration(db: &RoverDb, ty: &Ty) -> Option<AnyRsElement> {
    todo!()
}
