//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsTypeParameterList.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsTypeParameterList;

use crate::psi::element::{PsiElement, PsiNode};
use crate::psi::ext::AnyRsGenericParameter;

pub trait RsTypeParameterListExt {
    /// The parameters of the selected kinds, in order.
    fn get_generic_parameters(
        &self,
        db: &RoverDb,
        include_lifetimes: bool,
        include_types: bool,
        include_consts: bool,
    ) -> Vec<AnyRsGenericParameter>;
}

impl RsTypeParameterListExt for PsiNode<RsTypeParameterList> {
    fn get_generic_parameters(
        &self,
        db: &RoverDb,
        include_lifetimes: bool,
        include_types: bool,
        include_consts: bool,
    ) -> Vec<AnyRsGenericParameter> {
        self.stub_children_of_type::<AnyRsGenericParameter>(db)
            .into_iter()
            .filter(|it| match it {
                AnyRsGenericParameter::LifetimeParameter(_) => include_lifetimes,
                AnyRsGenericParameter::TypeParameter(_) => include_types,
                AnyRsGenericParameter::ConstParameter(_) => include_consts,
            })
            .collect()
    }
}
