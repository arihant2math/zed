//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/typing/RsTypedHandler.kt

use rover_base::text::TextSize;
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;

use crate::framework::editor::Editor;
use crate::typing::utils::TypedHandlerResult;

/// Whether a scheduled popup is still wanted once the document is committed, given the
/// committed file.
pub type AutoPopupCondition = Box<dyn Fn(&RoverDb, &RsFile) -> bool + Send + Sync>;

/// A popup to show after a char is typed, a request to IntelliJ's `AutoPopupController`.
pub enum AutoPopupRequest {
    /// Basic completion, shown if the condition holds.
    Completion(AutoPopupCondition),
    /// Parameter info of the call or struct literal at the caret.
    ParameterInfo,
}

impl std::fmt::Debug for AutoPopupRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AutoPopupRequest::Completion(_) => f.write_str("Completion"),
            AutoPopupRequest::ParameterInfo => f.write_str("ParameterInfo"),
        }
    }
}

/// Reindents a method call `.` typed at the start of a line and schedules completion and
/// parameter info popups after chars that start something completable.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct RsTypedHandler;

impl RsTypedHandler {
    /// Called after `c` was inserted at the caret of `editor`.
    pub fn char_typed(&self, db: &RoverDb, c: char, editor: &mut Editor) -> TypedHandlerResult {
        todo!()
    }

    /// Adjusts the indent of the line of a `.` of a dot expression at `offset` that starts the
    /// line. Returns whether the line was reindented.
    fn indent_dot_if_needed(
        &self,
        db: &RoverDb,
        editor: &mut Editor,
        file: &RsFile,
        offset: TextSize,
    ) -> bool {
        todo!()
    }

    /// Called before `char_typed` is inserted at the caret of `editor`. Returns the popup to
    /// schedule, whose condition is checked once the typed char is committed, if any.
    pub fn check_auto_popup(
        &self,
        db: &RoverDb,
        char_typed: char,
        editor: &Editor,
    ) -> (TypedHandlerResult, Option<AutoPopupRequest>) {
        todo!()
    }
}
