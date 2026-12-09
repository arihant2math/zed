//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/ElideLifetimesFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{AnyRsElement, PsiNode};
use rover_syntax::generated::nodes::{
    RsFunction, RsLifetimeParameter, RsRefLikeType, RsSelfParameter, RsTypeArgumentList,
    RsTypeParameterList, RsTypeReference, RsValueParameter, RsValueParameterList,
};

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Removes the lifetimes of a function signature that can be elided.
#[derive(Debug, Clone)]
pub struct ElideLifetimesFix {
    element: PsiNode<RsFunction>,
}

impl ElideLifetimesFix {
    pub fn new(element: PsiNode<RsFunction>) -> ElideLifetimesFix {
        ElideLifetimesFix { element }
    }
}

impl RsQuickFixBase for ElideLifetimesFix {
    type Element = PsiNode<RsFunction>;

    fn element(&self) -> &PsiNode<RsFunction> {
        &self.element
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.elide.lifetimes", &[])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsFunction>) {
        LifetimeRemover::default().visit_function(ctx, element);
    }
}

/// Removes the lifetime parameters of a function and the lifetimes in its parameter and
/// return types.
#[derive(Default)]
struct LifetimeRemover {
    bounds_lifetimes: Vec<PsiNode<RsLifetimeParameter>>,
}

impl LifetimeRemover {
    fn visit_function(&mut self, ctx: &mut ActionContext<'_>, fn_: &PsiNode<RsFunction>) {
        todo!()
    }

    /// Removes the lifetime parameters, and the whole list if only lifetimes are declared.
    fn visit_type_parameter_list(
        &mut self,
        ctx: &mut ActionContext<'_>,
        type_parameters: &PsiNode<RsTypeParameterList>,
    ) {
        todo!()
    }

    /// Removes the lifetime arguments, and the whole list if only lifetimes are passed.
    fn visit_type_argument_list(
        &mut self,
        ctx: &mut ActionContext<'_>,
        type_arguments: &PsiNode<RsTypeArgumentList>,
    ) {
        todo!()
    }

    fn visit_value_parameter_list(
        &mut self,
        ctx: &mut ActionContext<'_>,
        value_parameters: &PsiNode<RsValueParameterList>,
    ) {
        todo!()
    }

    fn visit_value_parameter(
        &mut self,
        ctx: &mut ActionContext<'_>,
        value_parameter: &PsiNode<RsValueParameter>,
    ) {
        todo!()
    }

    /// Replaces `&'a self` with `&self` and visits the explicit type of `self`.
    fn visit_self_parameter(
        &mut self,
        ctx: &mut ActionContext<'_>,
        self_parameter: &PsiNode<RsSelfParameter>,
    ) {
        todo!()
    }

    /// Replaces `&'a T` with `&T` after visiting `T`.
    fn visit_ref_like_type(&mut self, ctx: &mut ActionContext<'_>, ref_like: &PsiNode<RsRefLikeType>) {
        todo!()
    }

    fn visit_type_reference(
        &mut self,
        ctx: &mut ActionContext<'_>,
        type_reference: &PsiNode<RsTypeReference>,
    ) {
        todo!()
    }

    /// Visits the children of `element`.
    fn visit_element(&mut self, ctx: &mut ActionContext<'_>, element: &AnyRsElement) {
        todo!()
    }
}
