//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/console/RsConsoleFolding.kt

use rover_db::RoverDb;

/// Folds backtrace items (function names and source code locations) that do not belong to the
/// user's workspace.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsConsoleFolding;

impl RsConsoleFolding {
    pub fn get_placeholder_text(&self, db: &RoverDb, lines: &[String]) -> Option<String> {
        // We assume that each stacktrace record has two lines (function name and source code location).
        // Single line folds also cannot be re-folded after they are opened as of 2020.2
        if lines.len() < 2 {
            return None;
        }

        let count = lines.len() / 2;
        let call_text = if count == 1 { "call" } else { "calls" };
        Some(format!("<{count} internal {call_text}>"))
    }

    pub fn should_fold_line(&self, db: &RoverDb, line: &str) -> bool {
        todo!()
    }

    pub fn should_be_attached_to_the_previous_line(&self) -> bool {
        false
    }
}
