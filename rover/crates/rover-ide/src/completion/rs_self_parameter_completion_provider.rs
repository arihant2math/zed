//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsSelfParameterCompletionProvider.kt

use rover_base::icons::RsIcons;
use rover_core::lang_core::{DbPsiPattern, RsPsiPattern};
use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::psi::ext::{RsAbstractableExt, RsAbstractableOwner};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{
    RsFunction, RsPath, RsPathType, RsRefLikeType, RsValueParameter, RsValueParameterList,
};
use rover_syntax::pattern::{ProcessingContext, or, psi_element_of};
use rover_syntax::red::{SyntaxElement, SyntaxNode};

use crate::completion::lookup_elements::LookupElementsLookupElementExt;
use crate::completion::rs_completion_provider::RsCompletionProvider;
use crate::completion::rs_lookup_element::KeywordKind;
use crate::framework::completion::{
    CompletionParameters, CompletionProvider, CompletionResultSet, LookupElement,
};

/// Completes `self` as the first parameter of methods in impls.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsSelfParameterCompletionProvider;

impl CompletionProvider for RsSelfParameterCompletionProvider {
    fn add_completion_variants(
        &self,
        _db: &RoverDb,
        _parameters: &CompletionParameters,
        _context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        let element = LookupElement::create("self")
            .bold()
            .with_icon(RsIcons::BINDING)
            .to_keyword_element(KeywordKind::Keyword);
        result.add_element(element);
    }
}

impl RsCompletionProvider for RsSelfParameterCompletionProvider {
    fn element_pattern(&self) -> DbPsiPattern {
        let first_param = || {
            psi_element_of::<RsValueParameter>().with("isImplFirstParam", |element| {
                element
                    .as_node()
                    .is_some_and(|param| is_first_param_without_self(param))
            })
        };
        let pattern = RsPsiPattern::simple_path_pattern().with_parent(
            psi_element_of::<RsPath>().with_parent(or([
                psi_element_of::<RsPathType>().with_parent(first_param()),
                psi_element_of::<RsPathType>()
                    .with_parent(psi_element_of::<RsRefLikeType>().with_parent(first_param())),
            ])),
        );
        DbPsiPattern::new(pattern, "isInImpl", |db, element, _| {
            is_in_impl(db, element)
        })
    }
}

/// A parameter without a pattern that is the first one of a parameter list without `self`.
fn is_first_param_without_self(param: &SyntaxNode) -> bool {
    let Some(list) = param.parent().and_then(RsValueParameterList::cast) else {
        return false;
    };
    let in_function = list
        .syntax()
        .parent()
        .is_some_and(|function| RsFunction::can_cast(function.kind()));
    in_function
        && RsValueParameter::cast(param.clone()).is_some_and(|it| it.pat().is_none())
        && list.self_parameter().is_none()
        && list
            .value_parameter_list()
            .next()
            .is_some_and(|first| first.syntax() == param)
}

/// Whether the function of the parameter at `element` is an item of an impl.
fn is_in_impl(db: &RoverDb, element: &SyntaxElement) -> bool {
    let function = element
        .as_node()
        .cloned()
        .or_else(|| element.parent())
        .and_then(|node| {
            node.ancestors()
                .find(|ancestor| RsValueParameter::can_cast(ancestor.kind()))
        })
        .and_then(|param| param.parent()?.parent())
        .and_then(|function| PsiNode::new(RsNode::from(function)).cast::<RsFunction>());
    function.is_some_and(|function| matches!(function.owner(db), RsAbstractableOwner::Impl { .. }))
}
