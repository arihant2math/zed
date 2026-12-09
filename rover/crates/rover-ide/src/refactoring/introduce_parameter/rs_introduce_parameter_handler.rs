//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/introduceParameter/RsIntroduceParameterHandler.kt

use rover_core::psi::rs_file::RsFileBase;
use rover_core::types::extensions::ExtensionsRsExprExt;
use rover_db::RoverDb;
use rover_syntax::red::SyntaxToken;

use crate::framework::editor::Editor;
use crate::framework::refactoring::{RefactoringContext, RefactoringHandler};
use crate::refactoring::{
    find_candidate_expressions_to_extract, show_error_message_for_extract_parameter,
    show_expression_chooser,
};

use super::impl_::extract_expression;

const SELECTED_BLOCK_SHOULD_REPRESENT_AN_EXPRESSION: &str =
    "Selected block should represent an expression";
const INTRODUCE_SELECTION_ERROR: &str = "Cannot perform refactoring using selected element(s)";

#[derive(Debug, Clone, Copy, Default)]
pub struct RsIntroduceParameterHandler;

impl RefactoringHandler for RsIntroduceParameterHandler {
    fn is_available_on_element_in_editor_and_file(
        &self,
        _db: &RoverDb,
        _element: &SyntaxToken,
        _editor: &Editor,
        file: &RsFileBase,
    ) -> bool {
        file.as_file().is_some()
    }

    fn invoke(&self, ctx: &mut RefactoringContext<'_>) {
        let Some(file) = ctx.file.as_file() else {
            return;
        };
        let exprs: Vec<_> = find_candidate_expressions_to_extract(ctx.db, &*ctx.editor, file)
            .into_iter()
            .filter(|expr| {
                let ty = expr.type_(ctx.db);
                !ty.is_unit() && !ty.is_never()
            })
            .collect();

        match exprs.as_slice() {
            [] => {
                let message = if ctx.editor.has_selection() {
                    SELECTED_BLOCK_SHOULD_REPRESENT_AN_EXPRESSION
                } else {
                    INTRODUCE_SELECTION_ERROR
                };
                show_error_message_for_extract_parameter(ctx.editor, message);
            }
            [expr] => extract_expression(ctx, expr),
            _ => {
                let chosen = show_expression_chooser(ctx.db, &*ctx.editor, &mut *ctx.ui, &exprs);
                if let Some(expr) = chosen {
                    extract_expression(ctx, &expr);
                }
            }
        }
    }
}
