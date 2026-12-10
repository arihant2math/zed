use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use dashmap::DashMap;
use rover_base::ids::FileId;
use rover_base::stdext::HashCode;
use rover_base::vfs::VfsPath;
use rover_db::RoverDb;
use rover_db::index::SourceRootKind;
use rover_db::stubs::StubTree;
use rover_syntax::ptr::NodeKey;
use rustc_hash::FxBuildHasher;

use crate::macros::macro_expansion_manager::macro_expansion_manager;
use crate::macros::range_map::RangeMap;
use crate::psi::element::{AnyRsElement, FromPsiNode, PsiElement};
use crate::psi::ext::{AnyRsPossibleMacroCall, PsiElementExt, RsPossibleMacroCallExt};
use crate::psi::rs_file::RsFile;

/// The directory of the files of in-memory item expansions in the macro layer of the VFS.
const MEMORY_EXPANSIONS_DIR: &str = "rover_memory_expansions";

/// What is known about the expansion of a macro call that is not stored in the macro
/// expansion file system, e.g. a call inside an `impl`.
#[derive(Debug)]
pub struct MemoryExpansionFile {
    pub call: AnyRsPossibleMacroCall,
    pub ranges: Arc<RangeMap>,
}

/// The files of in-memory item expansions.
///
/// Like the files of the macro expansion file system, they are known to the database by
/// their text and stub, so the items of an expansion are stub-based and the syntax tree of the
/// file is only built when an item is accessed through it. They are not indexed.
#[derive(Debug, Default)]
pub struct MemoryExpansionFiles {
    files: DashMap<FileId, Arc<MemoryExpansionFile>, FxBuildHasher>,
    by_call: DashMap<(NodeKey, HashCode), FileId, FxBuildHasher>,
    next_name: AtomicU64,
}

impl MemoryExpansionFiles {
    pub fn get(db: &RoverDb) -> Arc<MemoryExpansionFiles> {
        db.service_or_register(|| Arc::new(MemoryExpansionFiles::default()))
    }

    /// The file of the expansion of `call` with the hash `mix_hash`, created if it does not
    /// exist yet.
    pub fn get_or_create(
        db: &RoverDb,
        call: &AnyRsPossibleMacroCall,
        mix_hash: HashCode,
        text: &str,
        stub: Option<Arc<StubTree>>,
        ranges: Option<&RangeMap>,
    ) -> RsFile {
        let files = MemoryExpansionFiles::get(db);
        let file_id = *files
            .by_call
            .entry((call.node_key(), mix_hash))
            .or_insert_with(|| {
                let name = files.next_name.fetch_add(1, Ordering::Relaxed);
                let path = VfsPath::new_macro(&format!("{MEMORY_EXPANSIONS_DIR}/mem_{name}.rs"));
                let file_id = db.create_ephemeral_file(
                    &path,
                    text.into(),
                    SourceRootKind::MacroExpansion,
                    stub,
                );
                files.files.insert(
                    file_id,
                    Arc::new(MemoryExpansionFile {
                        call: call.clone(),
                        ranges: Arc::new(ranges.cloned().unwrap_or(RangeMap::EMPTY)),
                    }),
                );
                macro_expansion_manager(db).register_expansion_context_provider(db);
                file_id
            });
        RsFile::from_file_id(db, file_id)
            .expect("invariant: an expansion file is a Rust file with a syntax tree")
    }

    pub fn find(db: &RoverDb, file_id: FileId) -> Option<Arc<MemoryExpansionFile>> {
        let files = db.try_service::<MemoryExpansionFiles>()?;
        files.files.get(&file_id).map(|it| it.clone())
    }
}

impl MemoryExpansionFile {
    /// The context of the elements of the expansion: the context of the macro call.
    pub fn context(&self, db: &RoverDb) -> Option<AnyRsElement> {
        let context = self.call.context_to_set_for_expansion(db)?;
        let has_context_file = context
            .containing_file(db)
            .and_then(|file| file.rs_file_skipping_code_fragments(db))
            .is_some();
        if has_context_file {
            AnyRsElement::from_psi_node(context)
        } else {
            None
        }
    }

    /// The number of expansions the expansion is nested in, including itself.
    pub fn depth(&self, db: &RoverDb) -> u32 {
        let context = self.call.context_to_set_for_expansion(db);
        let parent = context
            .and_then(|context| context.containing_rs_file_skipping_code_fragments(db))
            .and_then(|file| file.file_id())
            .and_then(|file_id| MemoryExpansionFiles::find(db, file_id));
        match parent {
            Some(parent) => parent.depth(db) + 1,
            None => 1,
        }
    }
}

/// Whether `file_id` is the file of an in-memory item expansion.
pub fn is_memory_expansion_file(db: &RoverDb, file_id: FileId) -> bool {
    MemoryExpansionFiles::find(db, file_id).is_some()
}
