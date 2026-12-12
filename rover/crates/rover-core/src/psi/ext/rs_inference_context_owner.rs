//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsInferenceContextOwner.kt

use rover_db::RoverDb;
use rover_db::cache::Deps;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsArrayType, RsConstParameter, RsConstant, RsDefaultParameterValue,
    RsExpressionCodeFragmentElement, RsFunction, RsPath, RsReplCodeFragmentElement,
    RsTypePathCodeFragmentElement, RsValuePathCodeFragmentElement, RsVariantDiscriminant,
};
use rover_syntax::red::TreeOrigin;

pub use crate::psi::element::AnyRsInferenceContextOwner;
use crate::psi::element::{AnyRsElement, FILE_KINDS, FromPsiNode, PsiElement, PsiNode, RsElement};
use crate::psi::ext::RsFunctionExt;
use crate::psi::rs_code_fragment::RsCodeFragment;
use crate::psi::rs_file::RsFileBase;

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
        let psi = self.psi();
        match SyntaxKind::from_raw(psi.raw_kind())? {
            SyntaxKind::ARRAY_TYPE => any_element(psi.cast::<RsArrayType>()?.expr(db)?),
            SyntaxKind::CONSTANT => any_element(psi.cast::<RsConstant>()?.expr(db)?),
            SyntaxKind::CONST_PARAMETER => any_element(psi.cast::<RsConstParameter>()?.expr(db)?),
            SyntaxKind::FUNCTION => any_element(psi.cast::<RsFunction>()?.block(db)?),
            SyntaxKind::VARIANT_DISCRIMINANT => {
                let expr = psi
                    .cast::<RsVariantDiscriminant>()?
                    .syntax_node(db)
                    .expr()?;
                any_element(PsiNode::new(expr))
            }
            SyntaxKind::EXPRESSION_CODE_FRAGMENT_ELEMENT => {
                any_element(RsCodeFragment::from_root(&psi.try_syntax(db)?)?.expr()?)
            }
            SyntaxKind::REPL_CODE_FRAGMENT_ELEMENT
            | SyntaxKind::VALUE_PATH_CODE_FRAGMENT_ELEMENT
            | SyntaxKind::TYPE_PATH_CODE_FRAGMENT_ELEMENT => any_element(psi),
            SyntaxKind::PATH => any_element(psi.cast::<RsPath>()?.type_argument_list(db)?),
            SyntaxKind::DEFAULT_PARAMETER_VALUE => {
                any_element(psi.cast::<RsDefaultParameterValue>()?.expr(db)?)
            }
            _ => None,
        }
    }

    fn create_cached_result<T>(&self, db: &RoverDb, value: T) -> (T, Deps) {
        let deps = if is_injected(db, self) || FILE_KINDS.contains(self.raw_kind()) {
            Deps::PSI_ANY
        } else {
            Deps::RUST_STRUCTURE.with_tree(self.tree_id())
        };
        (value, deps)
    }
}

fn any_element(element: impl PsiElement) -> Option<AnyRsElement> {
    AnyRsElement::from_psi_node(element.psi())
}

/// Whether the element is in code injected into another file. Injected PSI has no event
/// system of its own and only sees the changes of the host file.
fn is_injected(db: &RoverDb, element: &(impl PsiElement + ?Sized)) -> bool {
    let Some(RsFileBase::File(file)) = element.containing_file(db) else {
        return false;
    };
    file.psi()
        .as_ast()
        .is_some_and(|root| matches!(root.syntax().origin(), TreeOrigin::Doctest { .. }))
}
