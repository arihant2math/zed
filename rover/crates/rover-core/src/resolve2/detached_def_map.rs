//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve2/DetachedDefMap.kt

use std::sync::Arc;

use rover_base::user_data::Key;
use rover_db::RoverDb;
use rustc_hash::FxHashMap;

use crate::crate_::impl_::{DoctestCrate, FakeDetachedCrate};
use crate::crate_::{CratePersistentId, CrateRef};
use crate::psi::element::{AnyRsMod, PsiElement};
use crate::psi::ext::{AnyRsItemsOwner, RsMod, RsModRsItemsOwnerExt};
use crate::psi::rs_file::RsFile;
use crate::resolve2::crate_def_map::{CrateDefMap, ModData, RESOLVE_LOG};
use crate::resolve2::def_map_service::{DefMapService, DefMapServiceExt};
use crate::resolve2::facade_build_def_map::build_def_map;
use crate::resolve2::facade_resolve::{DataPsiHelper, RsModInfo};
use crate::resolve2::file_modification_tracker::FileModificationTrackerExt;

pub fn get_detached_mod_info(
    db: &RoverDb,
    scope: &AnyRsMod,
    crate_: &Arc<FakeDetachedCrate>,
) -> Option<RsModInfo> {
    get_mod_info_in_detached_crate(db, scope, &(crate_.clone() as CrateRef))
}

pub fn get_doctest_mod_info(
    db: &RoverDb,
    scope: &AnyRsMod,
    crate_: &Arc<DoctestCrate>,
) -> Option<RsModInfo> {
    get_mod_info_in_detached_crate(db, scope, &(crate_.clone() as CrateRef))
}

fn get_mod_info_in_detached_crate(
    db: &RoverDb,
    scope: &AnyRsMod,
    crate_: &CrateRef,
) -> Option<RsModInfo> {
    let def_map = db
        .def_map_service()
        .cached_get_def_map_for_non_cargo_crate(db, crate_)?;
    let data_psi_helper = DetachedFileDataPsiHelper {
        root: crate_.root_mod(db)?,
        def_map: def_map.clone(),
    };
    let mod_data = data_psi_helper.psi_to_data(db, &AnyRsItemsOwner::from(scope.clone()))?;
    Some(RsModInfo::new(
        def_map,
        mod_data,
        crate_.clone(),
        Some(Arc::new(data_psi_helper)),
    ))
}

struct DetachedFileDataPsiHelper {
    root: RsFile,
    def_map: Arc<CrateDefMap>,
}

impl DataPsiHelper for DetachedFileDataPsiHelper {
    fn psi_to_data(&self, db: &RoverDb, scope: &AnyRsItemsOwner) -> Option<Arc<ModData>> {
        let containing_file = scope.containing_file(db)?;
        if containing_file.as_file() != Some(&self.root) {
            return None;
        }
        match scope {
            AnyRsItemsOwner::File(file) if file == self.root.psi_node() => {
                Some(self.def_map.root.clone())
            }
            AnyRsItemsOwner::ModItem(mod_item) => {
                let super_mod = mod_item.super_(db)?;
                let super_mod_data = self.psi_to_data(db, &AnyRsItemsOwner::from(super_mod))?;
                let mod_name = mod_item.mod_name(db)?;
                super_mod_data.child_modules.read().get(&mod_name).cloned()
            }
            _ => None,
        }
    }

    fn data_to_psi(&self, db: &RoverDb, data: &ModData) -> Option<AnyRsItemsOwner> {
        if data.crate_ != self.def_map.crate_ {
            return None;
        }
        if data == &*self.def_map.root {
            return Some(AnyRsItemsOwner::File(self.root.psi_node().clone()));
        }
        let super_mod_data = data.parent()?;
        let super_mod = self.data_to_psi(db, &super_mod_data)?;
        super_mod
            .get_child_module(db, data.name())
            .map(AnyRsItemsOwner::from)
    }
}

impl DefMapService {
    fn cached_get_def_map_for_non_cargo_crate(
        &self,
        db: &RoverDb,
        crate_: &CrateRef,
    ) -> Option<Arc<CrateDefMap>> {
        if crate_.id().is_none() || crate_.cargo_target().is_some() {
            tracing::error!(
                target: RESOLVE_LOG,
                "Expected a non-Cargo crate with an id: {crate_:?}"
            );
            return None;
        }
        let crate_root = crate_.root_mod(db)?;

        let all_dependencies_def_maps = get_all_dependencies_def_maps(db, crate_);

        let mut dependencies_stamps: Vec<(CratePersistentId, i64)> = all_dependencies_def_maps
            .values()
            .map(|def_map| {
                let holder = self.get_def_map_holder(def_map.crate_);
                (def_map.crate_, holder.modification_count())
            })
            .collect();
        dependencies_stamps.sort_unstable_by_key(|&(crate_id, _)| crate_id);
        let mut dependencies: Vec<i64> = dependencies_stamps
            .into_iter()
            .map(|(_, stamp)| stamp)
            .collect();
        dependencies.push(crate_root.modification_stamp_for_resolve(db) as i64);

        let root_syntax = crate_root.psi_node().syntax(db);
        let data_holder = root_syntax.tree_root().user_data();
        if let Some(cached) = data_holder.get(&DEF_MAP_KEY)
            && cached.1 == dependencies
        {
            return Some(cached.0.clone());
        }
        let Some(def_map) = build_def_map(db, crate_, &all_dependencies_def_maps, None, false)
        else {
            tracing::error!(target: RESOLVE_LOG, "null detached DefMap for {crate_:?}");
            return None;
        };
        data_holder.put(&DEF_MAP_KEY, (def_map.clone(), dependencies));
        Some(def_map)
    }
}

/// The def map of a non-Cargo crate, together with the stamps it was computed for.
static DEF_MAP_KEY: Key<(Arc<CrateDefMap>, Vec<i64>)> = Key::new("DEF_MAP_KEY");

fn get_all_dependencies_def_maps(
    db: &RoverDb,
    crate_: &CrateRef,
) -> FxHashMap<CrateRef, Arc<CrateDefMap>> {
    let all_dependencies = crate_.flat_dependencies();
    let ids: Vec<CratePersistentId> = all_dependencies.iter().filter_map(|it| it.id()).collect();
    let crate_by_id: FxHashMap<CratePersistentId, &CrateRef> = all_dependencies
        .iter()
        .filter_map(|it| Some((it.id()?, it)))
        .collect();
    db.def_map_service()
        .get_or_update_if_needed_list(db, &ids)
        .into_iter()
        .filter_map(|(crate_id, def_map)| {
            let crate_ = *crate_by_id.get(&crate_id)?;
            Some((crate_.clone(), def_map?))
        })
        .collect()
}
