//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/MacroExpansionStubsProvider.kt

use std::sync::Arc;

use rover_db::index::FileContent;
use rover_db::macro_overlay::MacroExpansionOverlay;
use rover_db::stubs::StubTree;
use rover_db::RoverDb;
use rover_syntax::parser::parse_file_with_origin;
use rover_syntax::red::TreeOrigin;

use crate::macros::errors::MacroExpansionError;
use crate::macros::expanded_macro_storage::{MACRO_STORAGE_VERSION, parse_expansion_file_name};
use crate::macros::shared_cache::MacroExpansionSharedCache;
use crate::stubs::stub_builder::RsStubBuilder;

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
        if !MacroExpansionOverlay::is_expansion_path(file_content.path) {
            return None;
        }

        let (hash, _) = parse_expansion_file_name(file_content.path.name())
            .filter(|(_, version)| *version == MACRO_STORAGE_VERSION)?;

        MacroExpansionSharedCache::<MacroExpansionError>::get_instance(db).cached_build_stub(
            hash,
            || {
                let file = parse_file_with_origin(file_content.text, TreeOrigin::synthetic());
                Some(Arc::new(RsStubBuilder::build(&file.syntax_node())))
            },
        )
    }
}
