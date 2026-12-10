//! Inherent and trait impls recorded in [`CrateDefMap`]s.
//!
//! [`ModCollector`](crate::resolve2::mod_collector) records in [`CrateDefMap::impls`] the
//! modules that contain cfg-enabled impls, by the fingerprints of the impl self types. Since
//! def maps are built per crate after `#[cfg]` evaluation and macro expansion, looking impls up
//! in the def maps of a crate and of its transitive dependencies sees exactly the impls that
//! are part of the crate graph of that crate.

use std::sync::Arc;

use rover_db::RoverDb;
use rover_db::cache::{CacheKey, CacheNs};
use rover_syntax::generated::nodes::RsImplItem;
use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;

use crate::crate_::CrateRef;
use crate::psi::element::{AnyRsItemElement, FromPsiNode, PsiElement, PsiNode};
use crate::psi::ext::{
    AnyRsDocAndAttributeOwner, AnyRsItemsOwner, RsDocAndAttributeOwnerExt, RsGenericDeclarationExt,
    RsItemsOwnerExt, RsNamedElement,
};
use crate::psi::rs_psi_manager::rust_structure_or_any_psi_modification_tracker;
use crate::resolve2::crate_def_map::{CrateDefMap, ModData};
use crate::resolve2::def_map_service::DefMapServiceExt;
use crate::resolve2::facade_resolve::{DataPsiHelper, get_mod_info};
use crate::types::ty_fingerprint::TyFingerprint;
use crate::utils::evaluation::ThreeValuedLogic;

const SCOPE_IMPLS_KEY: CacheNs = CacheNs::new("SCOPE_IMPLS_KEY");

/// The cfg-enabled impls of a scope by the fingerprints of their self types.
pub type ImplsByFingerprint = FxHashMap<SmolStr, Vec<PsiNode<RsImplItem>>>;

/// A def map whose impls are visible from some crate, together with the mapping of its
/// modules to PSI for crates that are not Cargo-based (doctests and detached files).
#[derive(Clone)]
pub struct ImplsDefMap {
    pub def_map: Arc<CrateDefMap>,
    data_psi_helper: Option<Arc<dyn DataPsiHelper>>,
}

impl ImplsDefMap {
    /// The impls of the def map whose self types have the fingerprint `tyf`, without
    /// duplicates. The impls come in the order the def map collected their modules in, and in
    /// the source order inside a module.
    pub fn find_impls(&self, db: &RoverDb, tyf: &TyFingerprint) -> Vec<PsiNode<RsImplItem>> {
        let mut seen = FxHashSet::default();
        let mut impls = Vec::new();
        for mod_data in self.def_map.mods_with_impls(&tyf.name) {
            for scope in self.mod_scopes(db, &mod_data) {
                let Some(scope_impls) = scope_impls(db, &scope).get(&tyf.name).cloned() else {
                    continue;
                };
                impls.extend(scope_impls.into_iter().filter(|it| seen.insert(it.clone())));
            }
        }
        impls
    }

    fn mod_scopes(&self, db: &RoverDb, mod_data: &ModData) -> Vec<AnyRsItemsOwner> {
        if let Some(scope) = self
            .data_psi_helper
            .as_ref()
            .and_then(|helper| helper.data_to_psi(db, mod_data))
        {
            return vec![scope];
        }
        mod_data.to_rs_mod(db).into_iter().map(Into::into).collect()
    }
}

/// The def maps whose impls are visible from `crate_`: the def map of the crate itself, then
/// those of its transitive dependencies ordered by crate id.
pub fn impls_def_maps(db: &RoverDb, crate_: &CrateRef) -> Vec<ImplsDefMap> {
    let own = crate_
        .root_mod(db)
        .and_then(|root| get_mod_info(db, &AnyRsItemsOwner::File(root.psi_node().clone())));
    let (mut result, mut dependencies) = match own {
        Some(info) => {
            let dependencies: Vec<Arc<CrateDefMap>> = info
                .def_map
                .all_dependencies_def_maps()
                .values()
                .cloned()
                .collect();
            let own = ImplsDefMap {
                def_map: info.def_map,
                data_psi_helper: info.data_psi_helper,
            };
            (vec![own], dependencies)
        }
        None => {
            let def_map_service = db.def_map_service();
            let dependencies = crate_
                .flat_dependencies()
                .iter()
                .filter_map(|it| it.id())
                .filter_map(|id| def_map_service.get_or_update_if_needed(db, id))
                .collect();
            (Vec::new(), dependencies)
        }
    };
    dependencies.sort_by_key(|it| it.crate_);
    result.extend(dependencies.into_iter().map(|def_map| ImplsDefMap {
        def_map,
        data_psi_helper: None,
    }));
    result
}

/// The cfg-enabled impls declared directly in `scope` (including those produced by macros) and
/// in blocks of its items, by the fingerprints of their self types.
pub fn scope_impls(db: &RoverDb, scope: &AnyRsItemsOwner) -> Arc<ImplsByFingerprint> {
    let key = CacheKey::new(SCOPE_IMPLS_KEY, scope.node_key());
    let deps = rust_structure_or_any_psi_modification_tracker(db, &scope.psi());
    db.cached(key, deps, || {
        let mut impls = ImplsByFingerprint::default();
        scope.process_expanded_items_internal(db, false, &mut |element| {
            let Some(item) = AnyRsItemElement::from_psi_node(element.psi()) else {
                return false;
            };
            if !is_enabled_by_cfg_self(db, &item) {
                return false;
            }
            match &item {
                AnyRsItemElement::ModItem(_) | AnyRsItemElement::ModDeclItem(_) => return false,
                AnyRsItemElement::ImplItem(impl_) => add_impl(db, &mut impls, impl_),
                _ => {}
            }
            for nested in item.stub_descendants_of_type::<PsiNode<RsImplItem>>(db, true) {
                let is_deeply_enabled_by_cfg = nested
                    .ancestors(db)
                    .take_while(|it| it.node_key() != item.node_key())
                    .all(|it| is_enabled_by_cfg_self(db, &it));
                if is_deeply_enabled_by_cfg {
                    add_impl(db, &mut impls, &nested);
                }
            }
            false
        });
        Arc::new(impls)
    })
}

fn add_impl(db: &RoverDb, impls: &mut ImplsByFingerprint, impl_: &PsiNode<RsImplItem>) {
    let Some(type_reference) = impl_.type_reference(db) else {
        return;
    };
    let type_parameters: Vec<SmolStr> = impl_
        .type_parameters(db)
        .iter()
        .filter_map(|it| it.name(db))
        .collect();
    for fingerprint in
        TyFingerprint::create_rs_type_reference(db, &type_reference, &type_parameters)
    {
        impls
            .entry(fingerprint.name)
            .or_default()
            .push(impl_.clone());
    }
}

fn is_enabled_by_cfg_self(db: &RoverDb, element: &impl PsiElement) -> bool {
    AnyRsDocAndAttributeOwner::from_psi_node(element.psi())
        .is_none_or(|owner| owner.evaluate_cfg(db, None) != ThreeValuedLogic::False)
}
