//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve/indexes/RsAliasIndex.kt

use indexmap::IndexSet;
use rover_base::ids::FileId;
use rover_db::RoverDb;
use rover_db::index::SourceRootKind;
use smol_str::SmolStr;

use crate::crate_::crate_graph_service::CrateGraphServiceExt;
use crate::macros::macro_expansion_manager::macro_expansion_manager;
use crate::psi::rs_file::RsFile;
use crate::resolve::scope::RsWithMacrosProjectScope;
use crate::resolve2::find_file_inclusion_points_for;
use crate::stubs::stub_implementations::RsStubNode;
use crate::stubs::stub_indexing::RS_ALIAS_INDEX;
use crate::types::ty_fingerprint::TyFingerprint;

/// Names of type aliases and `use` aliases by the fingerprint of the type they alias, indexed by
/// [`RS_ALIAS_INDEX`](crate::stubs::stub_indexing::RS_ALIAS_INDEX).
pub struct RsAliasIndex;

impl RsAliasIndex {
    pub fn find_potential_aliases(db: &RoverDb, tyf: &TyFingerprint) -> Vec<SmolStr> {
        let scope = RsWithMacrosProjectScope::new().into();
        let mut result = IndexSet::new();
        for (file_id, stub_id) in
            db.stub_index_get(&RS_ALIAS_INDEX, &SmolStr::new(&tyf.name), &scope)
        {
            let Some(tree) = db.file_stub(file_id) else {
                continue;
            };
            let Some(name) =
                RsStubNode::new(&tree, stub_id).and_then(|stub| stub.name().map(SmolStr::new))
            else {
                continue;
            };
            if result.contains(&name) {
                continue;
            }
            if file_has_crates(db, file_id) {
                result.insert(name);
            }
        }
        result.into_iter().collect()
    }
}

/// Whether `RsFile.crates` of the file is not empty.
fn file_has_crates(db: &RoverDb, file_id: FileId) -> bool {
    let Some(file) = RsFile::from_file_id(db, file_id) else {
        return false;
    };
    if db.source_root(file_id) == SourceRootKind::MacroExpansion {
        return macro_expansion_manager(db)
            .get_crate_for_expansion_file(db, file_id)
            .and_then(|id| db.crate_graph().find_crate_by_id(db, id))
            .is_some();
    }
    // Only the crate of the picked inclusion point makes the crates of the file known.
    find_file_inclusion_points_for(db, &file)
        .iter()
        .min_by_key(|point| point.mod_data.crate_)
        .is_some_and(|point| {
            db.crate_graph()
                .find_crate_by_id(db, point.mod_data.crate_)
                .is_some()
        })
}
