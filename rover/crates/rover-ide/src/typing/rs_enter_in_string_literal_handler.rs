//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/typing/RsEnterInStringLiteralHandler.kt

use std::sync::LazyLock;

use regex::Regex;
use rover_base::text::TextSize;
use rover_db::RoverDb;

use crate::framework::editor::Editor;
use crate::typing::utils::EnterHandlerResult;

static UNESCAPED_NEWLINE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[^\\]\n").expect("invariant: valid regex"));

/// Continues a single-line string literal on the next line with a trailing `\` when Enter is
/// pressed inside it, and keeps the contents of raw literals unindented.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct RsEnterInStringLiteralHandler;

impl RsEnterInStringLiteralHandler {
    /// Called before the line break is inserted at `caret_offset` of the document of `editor`.
    /// The handler may modify the document and move `caret_offset` (where the line break is
    /// inserted) and `caret_advance` (how far the caret moves after it).
    pub fn preprocess_enter(
        &self,
        db: &RoverDb,
        editor: &mut Editor,
        caret_offset: &mut TextSize,
        caret_advance: &mut TextSize,
    ) -> EnterHandlerResult {
        todo!()
    }
}
