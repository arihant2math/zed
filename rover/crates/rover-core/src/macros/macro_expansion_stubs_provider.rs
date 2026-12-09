//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/MacroExpansionStubsProvider.kt

use std::sync::Arc;

use rover_db::RoverDb;
use rover_db::index::FileContent;
use rover_db::stubs::StubTree;

/// Provides prebuilt stubs of macro expansion files: the stub of an expansion is built once per
/// expansion (keyed by the mixed hash in the file name) and shared by all files with the same
/// expansion.
#[derive(Debug, Clone, Copy, Default)]
pub struct MacroExpansionStubsProvider;

impl MacroExpansionStubsProvider {
    pub fn find_stub(&self, db: &RoverDb, file_content: &FileContent<'_>) -> Option<Arc<StubTree>> {
        MacroExpansionStubsProvider::find_stub_for_macro_expansion_file(db, file_content)
    }

    /// The cached stub of the expansion file `file_content`. `None` if the file is not an
    /// expansion file of the current storage version.
    pub fn find_stub_for_macro_expansion_file(
        db: &RoverDb,
        file_content: &FileContent<'_>,
    ) -> Option<Arc<StubTree>> {
        todo!()
    }
}
