//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/actions/RsEnterHandler.kt

use rover_core::injected::RsDoctestLanguageInjectorRsElementExt;
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;

use crate::framework::editor::Editor;

/// Handles Enter typed inside a doctest language injection (see
/// `rover_core::injected::RsDoctestLanguageInjector`).
///
/// Enter handlers are piped: the platform handler (indents and other complex stuff), then this
/// handler, then the handler that just inserts a new line. Inside a doctest injection, Enter is
/// not handled in the injected file but outside of it, in the doc comment, so that the doc
/// comment prefix is continued.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsEnterHandler;

impl RsEnterHandler {
    /// Whether Enter at the caret of `editor` may be handled in the file of `editor` by the next
    /// handler of the chain.
    pub fn is_enabled_for_caret(&self, db: &RoverDb, editor: &Editor) -> bool {
        !RsFile::from_file_id(db, editor.file_id())
            .is_some_and(|file| file.is_doctest_injection(db))
    }
}
