//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/introduceConstant/RsIntroduceConstantHandler.kt

use rover_core::psi::element::PsiNode;
use rover_core::psi::rs_file::RsFileBase;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsExpr;
use rover_syntax::red::SyntaxToken;
use rustc_hash::FxHashSet;
use smol_str::SmolStr;

use crate::framework::editor::Editor;
use crate::framework::refactoring::{RefactoringContext, RefactoringHandler};
use crate::refactoring::introduce_constant::ui::InsertionCandidate;

#[derive(Debug, Clone, Copy, Default)]
pub struct RsIntroduceConstantHandler;

impl RsIntroduceConstantHandler {
    fn handle_expressions(ctx: &mut RefactoringContext<'_>, exprs: Vec<PsiNode<RsExpr>>) {
        todo!()
    }
}

impl RefactoringHandler for RsIntroduceConstantHandler {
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
        todo!()
    }
}

fn is_extractable(db: &RoverDb, expr: &PsiNode<RsExpr>) -> bool {
    todo!()
}

fn find_existing_bindings(
    db: &RoverDb,
    candidate: &InsertionCandidate,
    occurrences: &[PsiNode<RsExpr>],
) -> FxHashSet<SmolStr> {
    todo!()
}

fn replace_with_constant(
    ctx: &mut RefactoringContext<'_>,
    expr: &PsiNode<RsExpr>,
    occurrences: &[PsiNode<RsExpr>],
    candidate: &InsertionCandidate,
    existing_bindings: &FxHashSet<SmolStr>,
) {
    todo!()
}

fn extract_expression(ctx: &mut RefactoringContext<'_>, expr: &PsiNode<RsExpr>) {
    todo!()
}
