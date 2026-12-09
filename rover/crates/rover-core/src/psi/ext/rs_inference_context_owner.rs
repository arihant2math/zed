//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsInferenceContextOwner.kt

use rover_db::RoverDb;
use rover_db::cache::Deps;
use rover_syntax::generated::nodes::{
    RsArrayType, RsConstParameter, RsConstant, RsDefaultParameterValue,
    RsExpressionCodeFragmentElement, RsFunction, RsPath, RsReplCodeFragmentElement,
    RsTypePathCodeFragmentElement, RsValuePathCodeFragmentElement, RsVariantDiscriminant,
};

pub use crate::psi::element::AnyRsInferenceContextOwner;
use crate::psi::element::{AnyRsElement, PsiNode, RsElement};

/// An element that holds a type inference context for its descendants, see
/// `RsInferenceContext::infer`.
pub trait RsInferenceContextOwner: RsElement {}

macro_rules! inference_context_owners {
    ($($node:ty),+ $(,)?) => {
        $(impl RsInferenceContextOwner for PsiNode<$node> {})+
    };
}

inference_context_owners!(
    RsFunction,
    RsConstant,
    RsConstParameter,
    RsDefaultParameterValue,
    RsVariantDiscriminant,
    RsArrayType,
    RsPath,
    RsExpressionCodeFragmentElement,
    RsValuePathCodeFragmentElement,
    RsTypePathCodeFragmentElement,
    RsReplCodeFragmentElement,
);

impl RsInferenceContextOwner for AnyRsInferenceContextOwner {}

pub trait RsInferenceContextOwnerExt: RsInferenceContextOwner {
    /// The part of the owner that is type-checked: the body of a function, the expression of
    /// a constant, etc.
    fn body(&self, db: &RoverDb) -> Option<AnyRsElement>;

    /// `value` with the dependencies of the cached inference results of the owner: any PSI
    /// change for injected code and code fragments, the Rust structure and the modification
    /// tracker of the enclosing modification tracker owner otherwise.
    fn create_cached_result<T>(&self, db: &RoverDb, value: T) -> (T, Deps);
}

impl<O: RsInferenceContextOwner + ?Sized> RsInferenceContextOwnerExt for O {
    fn body(&self, db: &RoverDb) -> Option<AnyRsElement> {
        todo!()
    }

    fn create_cached_result<T>(&self, db: &RoverDb, value: T) -> (T, Deps) {
        todo!()
    }
}
