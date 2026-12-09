//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/generate/StructMember.kt

use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::AnyRsFieldDecl;
use rover_core::types::Substitution;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{
    RsNamedFieldDecl, RsStructItem, RsTupleFieldDecl, RsTypeReference,
};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct StructMember {
    pub argument_identifier: String,
    pub field_identifier: String,
    pub type_reference_text: String,
    pub field: AnyRsFieldDecl,
}

impl StructMember {
    pub fn dialog_representation(&self) -> String {
        format!("{}: {}", self.argument_identifier, self.type_reference_text)
    }

    pub fn from_struct(
        db: &RoverDb,
        struct_item: &PsiNode<RsStructItem>,
        substitution: &Substitution,
    ) -> Vec<StructMember> {
        todo!()
    }

    fn from_tuple_list(
        db: &RoverDb,
        tuple_field_list: &[PsiNode<RsTupleFieldDecl>],
        substitution: &Substitution,
    ) -> Vec<StructMember> {
        todo!()
    }

    fn from_field_list(
        db: &RoverDb,
        field_decl_list: &[PsiNode<RsNamedFieldDecl>],
        substitution: &Substitution,
    ) -> Vec<StructMember> {
        todo!()
    }
}

fn render(
    db: &RoverDb,
    type_reference: &PsiNode<RsTypeReference>,
    substitution: &Substitution,
) -> String {
    todo!()
}
