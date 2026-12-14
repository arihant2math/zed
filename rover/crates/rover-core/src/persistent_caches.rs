//! The on-disk caches of a workspace: the stubs and the syntax trees of library files (the
//! standard library and the dependencies) and the macro expansions with their stubs. Reopening
//! an unchanged workspace decodes them instead of parsing the libraries and expanding their
//! macros again.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use rover_base::openapiext::RsPathManager;
use rover_base::stdext::HashCode;
use rover_db::RoverDb;
use rover_db::files::PersistentSyntaxCache;
use rover_db::persistent::PersistentCache;
use rover_db::stubs::PersistentStubCache;
use rover_syntax::parser::{PARSER_VERSION, TREE_ENCODING_VERSION};

use crate::macros::errors::MacroExpansionError;
use crate::macros::expanded_macro_storage::MACRO_STORAGE_VERSION;
use crate::macros::shared_cache::MacroExpansionSharedCache;
use crate::stubs::stub_serialization::{RS_STUB_TREE_CODEC, STUB_SERIALIZATION_VERSION};

const STUBS_CACHE_NAME: &str = "stubs";
const MACROS_CACHE_NAME: &str = "macros";
const SYNTAX_CACHE_NAME: &str = "syntax";

/// What the cached data depends on besides the cache keys, which are hashes of file texts and
/// of macro definitions and calls.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PersistentCacheKey {
    /// The stub builder and the macro expanders are a part of the engine.
    engine: &'static str,
    /// Identifies the toolchain, e.g. the rustc version and the sysroot: proc macro servers and
    /// the standard library come with it.
    toolchain: String,
    /// The hash of the `Cargo.lock` files of the workspace: proc macro expansions depend on the
    /// versions of the proc macro crates.
    dependencies: HashCode,
}

impl PersistentCacheKey {
    pub fn new<'a>(
        toolchain: impl Into<String>,
        lock_files: impl IntoIterator<Item = &'a [u8]>,
    ) -> PersistentCacheKey {
        let dependencies = HashCode::compute_with(|hasher| {
            for lock_file in lock_files {
                hasher.update(&(lock_file.len() as u64).to_le_bytes());
                hasher.update(lock_file);
            }
        });
        PersistentCacheKey {
            engine: env!("CARGO_PKG_VERSION"),
            toolchain: toolchain.into(),
            dependencies,
        }
    }

    /// Stubs depend on the file texts only, so the stub cache is shared by different
    /// dependency sets of the same toolchain.
    fn stubs_fingerprint(&self) -> HashCode {
        HashCode::compute(&format!(
            "stubs {} {STUB_SERIALIZATION_VERSION} {}",
            self.engine, self.toolchain
        ))
    }

    /// Syntax trees depend on the file texts and the parser only.
    fn syntax_fingerprint(&self) -> HashCode {
        HashCode::compute(&format!(
            "syntax {} {PARSER_VERSION} {TREE_ENCODING_VERSION}",
            self.engine
        ))
    }

    fn macros_fingerprint(&self) -> HashCode {
        HashCode::compute(&format!(
            "macros {} {STUB_SERIALIZATION_VERSION} {MACRO_STORAGE_VERSION} {} {}",
            self.engine, self.toolchain, self.dependencies
        ))
    }
}

/// The persistent caches attached to a database, registered as its service.
#[derive(Debug)]
pub struct PersistentCaches {
    dir: PathBuf,
    key: PersistentCacheKey,
    stubs: Arc<PersistentStubCache>,
    syntax: Arc<PersistentSyntaxCache>,
    macros: Arc<PersistentCache>,
    saved_after_load: AtomicBool,
}

impl PersistentCaches {
    /// The cache directory of the workspace in `root`, in the per-user cache directory.
    pub fn default_dir(root: &Path) -> Option<PathBuf> {
        let root_hash = HashCode::compute(&root.to_string_lossy());
        Some(
            RsPathManager::plugin_dir_in_system()?
                .join("caches")
                .join(root_hash.to_string()),
        )
    }

    /// Opens the caches of `key` in `dir` and attaches them to `db`: the stubs of library files
    /// and the macro expansions are then taken from them and stored in them. Caches attached
    /// before are saved and replaced, unless they are the same.
    pub fn attach(db: &RoverDb, dir: &Path, key: PersistentCacheKey) -> Arc<PersistentCaches> {
        if let Some(attached) = db.try_service::<PersistentCaches>() {
            if attached.dir == dir && attached.key == key {
                return attached;
            }
            attached.save_logging_errors();
        }
        let caches = Arc::new(PersistentCaches {
            dir: dir.to_owned(),
            stubs: Arc::new(PersistentStubCache::new(
                Arc::new(PersistentCache::open(
                    dir,
                    STUBS_CACHE_NAME,
                    key.stubs_fingerprint(),
                )),
                RS_STUB_TREE_CODEC,
            )),
            syntax: Arc::new(PersistentSyntaxCache::new(Arc::new(PersistentCache::open(
                dir,
                SYNTAX_CACHE_NAME,
                key.syntax_fingerprint(),
            )))),
            macros: Arc::new(PersistentCache::open(
                dir,
                MACROS_CACHE_NAME,
                key.macros_fingerprint(),
            )),
            key,
            saved_after_load: AtomicBool::new(false),
        });
        db.set_persistent_stub_cache(Some(caches.stubs.clone()));
        db.set_persistent_syntax_cache(Some(caches.syntax.clone()));
        MacroExpansionSharedCache::<MacroExpansionError>::get_instance(db)
            .attach_persistent(Some(caches.macros.clone()));
        db.register_service(caches.clone());
        tracing::info!(
            "attached the persistent caches in {}: {:?} stubs, {:?} syntax trees, {:?} macros",
            dir.display(),
            caches.stubs.cache().stats(),
            caches.syntax.cache().stats(),
            caches.macros.stats()
        );
        caches
    }

    /// Saves and detaches the caches attached to `db`.
    pub fn detach(db: &RoverDb) {
        let Some(caches) = db.try_service::<PersistentCaches>() else {
            return;
        };
        caches.save_logging_errors();
        db.set_persistent_stub_cache(None);
        db.set_persistent_syntax_cache(None);
        MacroExpansionSharedCache::<MacroExpansionError>::get_instance(db).attach_persistent(None);
    }

    /// Saves the caches attached to `db`, e.g. when the server exits.
    pub fn save_attached(db: &RoverDb) {
        if let Some(caches) = db.try_service::<PersistentCaches>() {
            caches.save_logging_errors();
        }
    }

    /// Saves the caches the first time the macros of the workspace are expanded after they
    /// were attached, so that a crash does not lose the work of the initial load. Later
    /// changes are saved by [`PersistentCaches::save`] when the workspace is closed, rather
    /// than rewriting the caches on every edit. The syntax trees are left out: a save drops the
    /// entries not used since the cache was opened, and the trees a session needs are only known
    /// at its end.
    pub fn save_after_load(&self) {
        if !self.saved_after_load.swap(true, Ordering::AcqRel) {
            self.log_error(self.save_loaded());
        }
    }

    pub fn save(&self) -> io::Result<()> {
        self.save_loaded()?;
        self.syntax.cache().save()?;
        Ok(())
    }

    fn save_loaded(&self) -> io::Result<()> {
        self.stubs.cache().save()?;
        self.macros.save()?;
        Ok(())
    }

    fn save_logging_errors(&self) {
        self.log_error(self.save());
    }

    fn log_error(&self, result: io::Result<()>) {
        if let Err(error) = result {
            tracing::warn!(
                "failed to save the persistent caches in {}: {error}",
                self.dir.display()
            );
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn stubs(&self) -> &Arc<PersistentStubCache> {
        &self.stubs
    }

    pub fn syntax(&self) -> &Arc<PersistentSyntaxCache> {
        &self.syntax
    }

    pub fn macros(&self) -> &Arc<PersistentCache> {
        &self.macros
    }
}
