//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/introduceVariable/RsIntroduceVariableHandler.kt

use rover_base::bundle::RsBundle;
use rover_base::openapiext::Testmark;
use rover_core::psi::rs_file::RsFileBase;
use rover_db::RoverDb;
use rover_syntax::red::SyntaxToken;

use super::extract_expression;
use crate::framework::editor::{Editor, ErrorHint};
use crate::framework::refactoring::{RefactoringContext, RefactoringHandler};
use crate::refactoring::{find_candidate_expressions_to_extract, show_expression_chooser};

pub struct RsIntroduceVariableHandler;

impl RefactoringHandler for RsIntroduceVariableHandler {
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
        let db = ctx.db;
        let Some(file) = ctx.file.as_file().cloned() else {
            return;
        };
        let exprs = find_candidate_expressions_to_extract(db, &*ctx.editor, &file);

        if exprs.is_empty() {
            let text = if ctx.editor.has_selection() {
                "Selected block should represent an expression"
            } else {
                "Cannot perform refactoring using selected element(s)"
            };
            ctx.editor.add_error_hint(ErrorHint {
                text: text.to_owned(),
                position: None,
            });
            return;
        }

        let expr = if let [expr] = exprs.as_slice() {
            expr.clone()
        } else {
            let Some(expr) = show_expression_chooser(db, &*ctx.editor, &mut *ctx.ui, &exprs) else {
                return;
            };
            expr
        };
        extract_expression(
            ctx,
            &expr,
            false,
            &RsBundle::message("command.name.introduce.local.variable", &[]),
        );
    }
}

pub struct IntroduceVariableTestmarks;

impl IntroduceVariableTestmarks {
    pub const INVALID_NAME_PART: Testmark =
        Testmark::new("IntroduceVariableTestmarks.InvalidNamePart");
}
