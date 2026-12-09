//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsTypeArgumentList.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsLifetime, RsTypeArgumentList, RsTypeReference};

use crate::psi::element::{AnyRsElement, PsiNode};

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
        todo!()
    }

    fn lifetime_arguments(&self, db: &RoverDb) -> Vec<PsiNode<RsLifetime>> {
        self.lifetime_list(db)
    }

    fn type_arguments(&self, db: &RoverDb) -> Vec<PsiNode<RsTypeReference>> {
        todo!()
    }

    fn const_arguments(&self, db: &RoverDb) -> Vec<AnyRsElement> {
        todo!()
    }
}
