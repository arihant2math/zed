//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsTypeArgumentList.kt

use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsAssocTypeBinding, RsExpr, RsLifetime, RsPathType, RsTypeArgumentList, RsTypeReference,
};

use crate::psi::element::{AnyRsElement, PsiElement, PsiNode};
use crate::psi::ext::RsReferenceElement;
use crate::types::ty::ty_primitive::TyPrimitive;

pub trait RsTypeArgumentListExt {
    /// The arguments of the selected kinds, in order.
    fn get_generic_arguments(
        &self,
        db: &RoverDb,
        include_lifetimes: bool,
        include_types: bool,
        include_consts: bool,
        include_assoc_bindings: bool,
    ) -> Vec<AnyRsElement>;

    fn lifetime_arguments(&self, db: &RoverDb) -> Vec<PsiNode<RsLifetime>>;

    /// The type arguments: the type references that do not resolve to constants, functions
    /// or const parameters.
    fn type_arguments(&self, db: &RoverDb) -> Vec<PsiNode<RsTypeReference>>;

    /// The const arguments: expressions and type references that are not type arguments.
    fn const_arguments(&self, db: &RoverDb) -> Vec<AnyRsElement>;
}

impl RsTypeArgumentListExt for PsiNode<RsTypeArgumentList> {
    fn get_generic_arguments(
        &self,
        db: &RoverDb,
        include_lifetimes: bool,
        include_types: bool,
        include_consts: bool,
        include_assoc_bindings: bool,
    ) -> Vec<AnyRsElement> {
        let type_arguments = self.type_arguments(db);
        self.stub_children_of_type::<AnyRsElement>(db)
            .into_iter()
            .filter(|element| {
                let kind = element.raw_kind();
                if RsLifetime::can_cast(kind) {
                    include_lifetimes
                } else if RsTypeReference::can_cast(kind)
                    && element
                        .cast::<PsiNode<RsTypeReference>>()
                        .is_some_and(|it| type_arguments.contains(&it))
                {
                    include_types
                } else if RsExpr::can_cast(kind) || RsTypeReference::can_cast(kind) {
                    include_consts
                } else if RsAssocTypeBinding::can_cast(kind) {
                    include_assoc_bindings
                } else {
                    false
                }
            })
            .collect()
    }

    fn lifetime_arguments(&self, db: &RoverDb) -> Vec<PsiNode<RsLifetime>> {
        self.lifetime_list(db)
    }

    fn type_arguments(&self, db: &RoverDb) -> Vec<PsiNode<RsTypeReference>> {
        self.type_reference_list(db)
            .into_iter()
            .filter(|reference| {
                let Some(path) = reference.cast::<RsPathType>().and_then(|ty| ty.path(db)) else {
                    return true;
                };
                let element = path
                    .reference(db)
                    .and_then(|reference| reference.resolve(db));
                let is_value = element.is_some_and(|it| {
                    matches!(
                        SyntaxKind::from_raw(it.raw_kind()),
                        Some(
                            SyntaxKind::CONSTANT
                                | SyntaxKind::FUNCTION
                                | SyntaxKind::CONST_PARAMETER
                        )
                    )
                });
                !is_value || TyPrimitive::from_path(db, &path, true, None).is_some()
            })
            .collect()
    }

    fn const_arguments(&self, db: &RoverDb) -> Vec<AnyRsElement> {
        let type_arguments = self.type_arguments(db);
        self.stub_children_of_type::<AnyRsElement>(db)
            .into_iter()
            .filter(|element| {
                let kind = element.raw_kind();
                RsExpr::can_cast(kind)
                    || RsTypeReference::can_cast(kind)
                        && !element
                            .cast::<PsiNode<RsTypeReference>>()
                            .is_some_and(|it| type_arguments.contains(&it))
            })
            .collect()
    }
}
