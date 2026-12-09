//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/extractFunction/RsExtractFunctionHandler.kt

use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::psi::rs_file::RsFileBase;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsExpr, RsExprStmt, RsFunction, RsImplItem};
use rover_syntax::red::SyntaxToken;
use rover_syntax::syntax_editor::SyntaxEditor;

use super::rs_extract_function_config::RsExtractFunctionConfig;
use crate::framework::editor::Editor;
use crate::framework::refactoring::{RefactoringContext, RefactoringHandler};

/// Extracts the selected statements or expression into a new function.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsExtractFunctionHandler;

impl RefactoringHandler for RsExtractFunctionHandler {
    fn is_available_on_element_in_editor_and_file(
        &self,
        _db: &RoverDb,
        _element: &SyntaxToken,
        _editor: &Editor,
        _file: &RsFileBase,
    ) -> bool {
        true
    }

    fn invoke(&self, ctx: &mut RefactoringContext<'_>) {
        todo!()
    }
}

impl RsExtractFunctionHandler {
    fn extract_function(&self, ctx: &mut RefactoringContext<'_>, config: &RsExtractFunctionConfig) {
        todo!()
    }

    /// Inserts the extracted function after the function it is extracted from, or into an
    /// inherent impl of the type if that function is a trait impl member. Returns the inserted
    /// function.
    fn add_extracted_function(
        &self,
        ctx: &mut RefactoringContext<'_>,
        config: &RsExtractFunctionConfig,
        factory: &RsPsiFactory,
    ) -> Option<PsiNode<RsFunction>> {
        todo!()
    }

    /// Rewrites the control flow expressions of the freshly created `function` that leave the
    /// extracted code so that the function reports them according to the return kind.
    fn adjust_control_flow(
        &self,
        db: &RoverDb,
        config: &RsExtractFunctionConfig,
        function: RsFunction,
    ) -> RsFunction {
        todo!()
    }

    fn replace_each_with_return(
        &self,
        db: &RoverDb,
        elements: &[PsiNode<RsNode>],
        factory: &RsPsiFactory,
        editor: &mut SyntaxEditor,
        get_value: impl Fn(Option<String>) -> String,
    ) {
        todo!()
    }

    fn get_control_flow_value(
        &self,
        db: &RoverDb,
        element: &PsiNode<RsNode>,
    ) -> Option<PsiNode<RsExpr>> {
        todo!()
    }

    fn wrap_with(
        &self,
        db: &RoverDb,
        stmt: &PsiNode<RsExprStmt>,
        constructor: &str,
        factory: &RsPsiFactory,
        editor: &mut SyntaxEditor,
    ) {
        todo!()
    }

    /// Finds the inherent impl corresponding to `trait_impl` among the impls at the same tree
    /// level (e.g. top-level impls if `trait_impl` is a top-level impl).
    fn find_existing_inherent_impl(
        &self,
        db: &RoverDb,
        trait_impl: &PsiNode<RsImplItem>,
    ) -> Option<PsiNode<RsImplItem>> {
        todo!()
    }

    /// Inserts an empty inherent impl for the type of `trait_impl` right after it and returns
    /// the inserted impl.
    fn create_new_inherent_impl(
        &self,
        ctx: &mut RefactoringContext<'_>,
        trait_impl: &PsiNode<RsImplItem>,
        factory: &RsPsiFactory,
    ) -> Option<PsiNode<RsImplItem>> {
        todo!()
    }

    /// The extracted function is inserted with the original parameter names; renames them to
    /// the names chosen by the user.
    fn rename_function_parameters(
        &self,
        ctx: &mut RefactoringContext<'_>,
        function: &PsiNode<RsFunction>,
        new_names: &[String],
    ) {
        todo!()
    }

    fn replace_old_statements_with_call_expr(
        &self,
        db: &RoverDb,
        config: &RsExtractFunctionConfig,
        factory: &RsPsiFactory,
        editor: &mut SyntaxEditor,
    ) {
        todo!()
    }

    fn generate_function_call_full(
        &self,
        db: &RoverDb,
        config: &RsExtractFunctionConfig,
    ) -> String {
        todo!()
    }

    fn generate_function_call(&self, db: &RoverDb, config: &RsExtractFunctionConfig) -> String {
        todo!()
    }
}
