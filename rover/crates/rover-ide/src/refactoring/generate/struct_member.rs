//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/generate/StructMember.kt

use rover_core::presentation::{
    PsiRenderingOptions, RsPsiRendererExt, TypeSubstitutingPsiRenderer,
};
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::{AnyRsFieldDecl, RsFieldsOwnerExt, RsStructItemExt};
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
        if struct_item.is_tuple_struct(db) {
            StructMember::from_tuple_list(db, &struct_item.positional_fields(db), substitution)
        } else {
            StructMember::from_field_list(db, &struct_item.named_fields(db), substitution)
        }
    }

    fn from_tuple_list(
        db: &RoverDb,
        tuple_field_list: &[PsiNode<RsTupleFieldDecl>],
        substitution: &Substitution,
    ) -> Vec<StructMember> {
        tuple_field_list
            .iter()
            .enumerate()
            .map(|(index, tuple_field)| {
                let type_name = tuple_field
                    .type_reference(db)
                    .map(|it| render(db, &it, substitution))
                    .unwrap_or_else(|| "()".to_owned());
                StructMember {
                    argument_identifier: format!("field{index}"),
                    field_identifier: "()".to_owned(),
                    type_reference_text: type_name,
                    field: AnyRsFieldDecl::from(tuple_field.clone()),
                }
            })
            .collect()
    }

    fn from_field_list(
        db: &RoverDb,
        field_decl_list: &[PsiNode<RsNamedFieldDecl>],
        substitution: &Substitution,
    ) -> Vec<StructMember> {
        field_decl_list
            .iter()
            .map(|field| {
                let identifier = field
                    .syntax_node(db)
                    .identifier()
                    .map(|it| it.text().to_owned());
                StructMember {
                    argument_identifier: identifier.clone().unwrap_or_else(|| "()".to_owned()),
                    field_identifier: format!("{}:()", identifier.as_deref().unwrap_or("null")),
                    type_reference_text: field
                        .type_reference(db)
                        .map(|it| render(db, &it, substitution))
                        .unwrap_or_else(|| "()".to_owned()),
                    field: AnyRsFieldDecl::from(field.clone()),
                }
            })
            .collect()
    }
}

fn render(
    db: &RoverDb,
    type_reference: &PsiNode<RsTypeReference>,
    substitution: &Substitution,
) -> String {
    let options = PsiRenderingOptions {
        short_paths: false,
        ..PsiRenderingOptions::default()
    };
    TypeSubstitutingPsiRenderer::new(options, substitution.clone())
        .render_type_reference(db, type_reference)
}
