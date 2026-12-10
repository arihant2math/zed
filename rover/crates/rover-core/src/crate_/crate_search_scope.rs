use std::sync::Arc;

use rover_base::ids::FileId;
use rover_db::{CacheKey, CacheNs, Deps, GlobalSearchScope, RoverDb};
use rustc_hash::FxHashSet;

use crate::crate_::{CrateGraphServiceExt, CratePersistentId, CrateRef};
use crate::resolve2::DefMapServiceExt;

const CRATE_FILES: CacheNs = CacheNs::new("Crate.files");

/// The files of the module tree of the crate `crate_id`, including the files included with
/// `include!()`, as recorded by its def map.
pub fn crate_files(db: &RoverDb, crate_id: CratePersistentId) -> Arc<FxHashSet<FileId>> {
    let compute = || {
        let files = db
            .def_map_service()
            .get_or_update_if_needed(db, crate_id)
            .map(|def_map| def_map.file_infos.read().keys().copied().collect())
            .unwrap_or_default();
        Arc::new(files)
    };
    // Def maps aren't updated in dumb mode, so the files may be outdated.
    if db.is_dumb_mode() {
        return compute();
    }
    db.cached(
        CacheKey::new(CRATE_FILES, crate_id),
        Deps::RUST_STRUCTURE | Deps::DEPS_STRUCTURE | Deps::CARGO,
        compute,
    )
}

/// The files of `crates`, or `None` if some of them is fake, i.e. its files can't be
/// enumerated. Crates without a root module have no files.
pub fn crates_search_scope(db: &RoverDb, crates: &[CrateRef]) -> Option<GlobalSearchScope> {
    if crates.iter().any(|it| it.is_fake()) {
        return None;
    }
    let ids: Vec<CratePersistentId> = crates.iter().filter_map(|it| it.id()).collect();
    db.def_map_service().get_or_update_if_needed_list(db, &ids);
    let mut files = FxHashSet::default();
    for id in ids {
        files.extend(crate_files(db, id).iter().copied());
    }
    Some(GlobalSearchScope::Files(Arc::new(files)))
}

/// The files that can refer to the public items of `crates`: the files of the transitive
/// reverse dependencies of `crates`. `None` if every crate of the graph depends on `crates`
/// (like on the standard library), so that no file can be excluded, or if the crates aren't
/// part of the crate graph.
pub fn reverse_dependencies_search_scope(
    db: &RoverDb,
    crates: &[CrateRef],
) -> Option<GlobalSearchScope> {
    if crates.is_empty() || crates.iter().any(|it| it.is_fake()) {
        return None;
    }
    let crate_graph = db.crate_graph();
    let rdeps = crate_graph.reverse_dependencies_closure(db, crates);
    if rdeps.len() >= crate_graph.top_sorted_crates(db).len() {
        return None;
    }
    crates_search_scope(db, &rdeps)
}
