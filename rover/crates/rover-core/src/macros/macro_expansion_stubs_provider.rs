//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/MacroExpansionStubsProvider.kt

use std::sync::Arc;

use rover_base::vfs::VfsPath;
use rover_db::RoverDb;
use rover_db::index::FileContent;
use rover_db::macro_overlay::MacroExpansionOverlay;
use rover_db::stubs::StubTree;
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
    /// Makes `db` take the stubs of expansion files from its [`MacroExpansionSharedCache`].
    pub fn register(db: &RoverDb) {
        let cache = MacroExpansionSharedCache::<MacroExpansionError>::get_instance(db);
        db.set_prebuilt_stubs_provider(move |path, text| {
            MacroExpansionStubsProvider::find_stub_in(&cache, path, text)
        });
    }

    pub fn find_stub(&self, db: &RoverDb, file_content: &FileContent<'_>) -> Option<Arc<StubTree>> {
        MacroExpansionStubsProvider::find_stub_for_macro_expansion_file(db, file_content)
    }

    /// The cached stub of the expansion file `file_content`. `None` if the file is not an
    /// expansion file of the current storage version.
    pub fn find_stub_for_macro_expansion_file(
        db: &RoverDb,
        file_content: &FileContent<'_>,
    ) -> Option<Arc<StubTree>> {
        MacroExpansionStubsProvider::find_stub_in(
            &MacroExpansionSharedCache::<MacroExpansionError>::get_instance(db),
            file_content.path,
            file_content.text,
        )
    }

    fn find_stub_in(
        cache: &MacroExpansionSharedCache<MacroExpansionError>,
        path: &VfsPath,
        text: &str,
    ) -> Option<Arc<StubTree>> {
        if !MacroExpansionOverlay::is_expansion_path(path) {
            return None;
        }

        let (hash, _) = parse_expansion_file_name(path.name())
            .filter(|(_, version)| *version == MACRO_STORAGE_VERSION)?;

        cache.cached_build_stub(hash, || {
            let file = parse_file_with_origin(text, TreeOrigin::synthetic());
            Some(Arc::new(RsStubBuilder::build(&file.syntax_node())))
        })
    }
}
