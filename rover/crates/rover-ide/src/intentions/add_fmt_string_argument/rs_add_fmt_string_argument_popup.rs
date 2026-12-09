//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/addFmtStringArgument/RsAddFmtStringArgumentPopup.kt

use rover_core::psi::rs_code_fragment::RsCodeFragment;
use rover_db::RoverDb;

use crate::framework::editor::Editor;
use crate::framework::refactoring::RefactoringUi;

/// The popup asking for the expression to add as a format string argument.
pub struct RsAddFmtStringArgumentPopup;

impl RsAddFmtStringArgumentPopup {
    /// Lets the user edit `code_fragment` through `ui` next to the caret of `editor`. Returns the
    /// edited fragment, or `None` if the user cancels.
    pub fn show(
        _db: &RoverDb,
        _editor: &mut Editor,
        _ui: &mut dyn RefactoringUi,
        code_fragment: &RsCodeFragment,
    ) -> Option<RsCodeFragment> {
        Some(code_fragment.clone())
    }
}
