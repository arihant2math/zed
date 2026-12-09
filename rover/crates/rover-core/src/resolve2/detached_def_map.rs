//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve2/DetachedDefMap.kt

use std::sync::Arc;

use rover_base::user_data::Key;
use rover_db::RoverDb;
use rustc_hash::FxHashMap;

use crate::crate_::CrateRef;
use crate::crate_::impl_::{DoctestCrate, FakeDetachedCrate};
use crate::psi::element::AnyRsMod;
use crate::psi::ext::AnyRsItemsOwner;
use crate::psi::rs_file::RsFile;
use crate::resolve2::crate_def_map::{CrateDefMap, ModData};
use crate::resolve2::def_map_service::DefMapService;
use crate::resolve2::facade_resolve::{DataPsiHelper, RsModInfo};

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
    todo!()
}

struct DetachedFileDataPsiHelper {
    root: RsFile,
    def_map: Arc<CrateDefMap>,
}

impl DataPsiHelper for DetachedFileDataPsiHelper {
    fn psi_to_data(&self, db: &RoverDb, scope: &AnyRsItemsOwner) -> Option<Arc<ModData>> {
        todo!()
    }

    fn data_to_psi(&self, db: &RoverDb, data: &ModData) -> Option<AnyRsItemsOwner> {
        todo!()
    }
}

impl DefMapService {
    fn cached_get_def_map_for_non_cargo_crate(
        &self,
        db: &RoverDb,
        crate_: &CrateRef,
    ) -> Option<Arc<CrateDefMap>> {
        todo!()
    }
}

/// The def map of a non-Cargo crate, together with the stamps it was computed for.
static DEF_MAP_KEY: Key<(Arc<CrateDefMap>, Vec<i64>)> = Key::new("DEF_MAP_KEY");

fn get_all_dependencies_def_maps(
    db: &RoverDb,
    crate_: &CrateRef,
) -> FxHashMap<CrateRef, Arc<CrateDefMap>> {
    todo!()
}
