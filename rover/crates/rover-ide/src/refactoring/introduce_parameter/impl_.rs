//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/introduceParameter/impl.kt

use rover_core::psi::element::{AnyRsElement, PsiElement, PsiNode};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::resolve::ref_::RsReference;
use rover_syntax::generated::nodes::{
    RsExpr, RsFunction, RsTypeReference, RsValueArgumentList, RsValueParameter,
    RsValueParameterList,
};
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::framework::refactoring::RefactoringContext;

pub fn extract_expression(ctx: &mut RefactoringContext<'_>, expr: &PsiNode<RsExpr>) {
    todo!()
}

fn replace_expression_occurrences(
    ctx: &mut RefactoringContext<'_>,
    expr: &PsiNode<RsExpr>,
    function: &PsiNode<RsFunction>,
) {
    todo!()
}

fn replace_expression(
    ctx: &mut RefactoringContext<'_>,
    function: &PsiNode<RsFunction>,
    exprs: &[PsiNode<RsExpr>],
) {
    todo!()
}

fn find_enclosing_functions(
    ctx: &RefactoringContext<'_>,
    expr: &PsiNode<RsExpr>,
) -> Vec<PsiNode<RsFunction>> {
    expr.ancestors_of_type::<PsiNode<RsFunction>>(ctx.db)
        .collect()
}

struct ParamIntroducer<'a, 'db> {
    ctx: &'a mut RefactoringContext<'db>,
    psi_factory: RsPsiFactory,
}

impl<'a, 'db> ParamIntroducer<'a, 'db> {
    fn new(ctx: &'a mut RefactoringContext<'db>) -> ParamIntroducer<'a, 'db> {
        ParamIntroducer {
            ctx,
            psi_factory: RsPsiFactory::new(),
        }
    }

    /// Introduces a new parameter to the chosen function and replaces chosen expression
    /// occurrences with a newly introduced param.
    ///
    /// * `function`: function to append a new param
    /// * `exprs`: expressions to be replaced with a new param
    /// * `replace_for_trait`: if true then the new param will be introduced for all trait
    ///   function implementations
    fn replace_expressions(
        &mut self,
        function: &PsiNode<RsFunction>,
        exprs: &[PsiNode<RsExpr>],
        replace_for_trait: bool,
    ) {
        todo!()
    }

    fn append_new_argument(
        &self,
        editor: &mut SyntaxEditor,
        usages: &[AnyRsElement],
        value: &PsiNode<RsExpr>,
    ) {
        todo!()
    }

    fn find_function_usages(&self, chosen_function: &PsiNode<RsFunction>) -> Vec<AnyRsElement> {
        todo!()
    }

    fn get_trait_and_impls(
        &self,
        trait_function: &PsiNode<RsFunction>,
    ) -> Vec<PsiNode<RsFunction>> {
        todo!()
    }

    fn find_function_usages_with_impl(
        &self,
        trait_function: &PsiNode<RsFunction>,
    ) -> Vec<AnyRsElement> {
        self.get_trait_and_impls(trait_function)
            .iter()
            .flat_map(|function| self.find_function_usages(function))
            .collect()
    }

    fn find_descendant_function(
        &self,
        trait_impl_ref: &dyn RsReference,
        function_to_search: &PsiNode<RsFunction>,
    ) -> Option<PsiNode<RsFunction>> {
        todo!()
    }

    fn create_param(&self, name: &str, type_ref: &RsTypeReference) -> RsValueParameter {
        self.create_param_list(name, type_ref)
            .value_parameter_list()
            .next()
            .expect("invariant: the created parameter list has a parameter")
    }

    fn create_param_list(&self, name: &str, type_ref: &RsTypeReference) -> RsValueParameterList {
        self.psi_factory
            .create_simple_value_parameter_list(name, type_ref)
    }

    fn introduce_value_argument(
        &self,
        editor: &mut SyntaxEditor,
        value: &PsiNode<RsExpr>,
        argument_list: &PsiNode<RsValueArgumentList>,
    ) {
        todo!()
    }

    fn introduce_param(
        &self,
        editor: &mut SyntaxEditor,
        func: &PsiNode<RsFunction>,
        name: &str,
        type_ref: &RsTypeReference,
    ) -> Option<RsValueParameter> {
        todo!()
    }
}
