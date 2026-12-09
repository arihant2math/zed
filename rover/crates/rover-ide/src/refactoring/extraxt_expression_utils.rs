//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/extraxtExpressionUtils.kt

use rover_core::psi::element::{PsiElement, PsiNode, RsElement};
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsExpr, RsPatBinding};

use crate::framework::editor::Editor;

/// The expressions the introduce refactorings can extract: the expression in the selection if
/// there is one, otherwise the expression at the caret and its ancestors up to the enclosing
/// block, except path expressions.
pub fn find_candidate_expressions_to_extract(
    db: &RoverDb,
    editor: &Editor,
    file: &RsFile,
) -> Vec<PsiNode<RsExpr>> {
    todo!()
}

/// The occurrences of `expr` in its enclosing block (or item outside of functions), all of
/// which are replaced if the user chooses to replace all of them.
pub fn find_occurrences(db: &RoverDb, expr: &PsiNode<RsExpr>) -> Vec<PsiNode<RsExpr>> {
    todo!()
}

/// The expressions inside `parent` equivalent to `expr`, not looking into found occurrences.
pub fn find_occurrences_with_parent(
    db: &RoverDb,
    parent: &impl RsElement,
    expr: &PsiNode<RsExpr>,
) -> Vec<PsiNode<RsExpr>> {
    todo!()
}

/// Moves the caret of `editor` to the name of the first binding in `element` (to the start of
/// the document if there is none) and returns the binding.
pub fn move_editor_to_name_element<E: PsiElement>(
    db: &RoverDb,
    editor: &mut Editor,
    element: Option<&E>,
) -> Option<PsiNode<RsPatBinding>> {
    todo!()
}

pub trait ExtraxtExpressionUtilsExt: PsiElement {
    /// The first binding among the descendants of the element.
    fn find_binding(&self, db: &RoverDb) -> Option<PsiNode<RsPatBinding>>;
}

impl<T: PsiElement + ?Sized> ExtraxtExpressionUtilsExt for T {
    fn find_binding(&self, db: &RoverDb) -> Option<PsiNode<RsPatBinding>> {
        self.descendant_of_type_strict(db)
    }
}
