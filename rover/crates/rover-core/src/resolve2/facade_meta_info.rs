//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve2/FacadeMetaInfo.kt

use rover_db::RoverDb;
use rustc_hash::FxHashSet;
use smol_str::SmolStr;

use crate::psi::element::{AnyRsElement, AnyRsMod, AnyRsNamedElement, RsElement};
use crate::psi::ext::AnyRsItemsOwner;
use crate::resolve::impl_lookup::DEFAULT_RECURSION_LIMIT;
use crate::resolve::scope_entry::Namespace;
use crate::resolve2::crate_def_map::{CrateDefMap, FileId, PerNs, VisItem};
use crate::resolve2::facade_resolve::{RsModInfo, get_mod_info};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NamedItem {
    pub name: SmolStr,
    pub item: AnyRsNamedElement,
}

pub trait FacadeMetaInfoRsModExt {
    /// Items added to `context` by a glob import of `self`.
    fn exported_items(&self, db: &RoverDb, context: &AnyRsMod) -> Vec<NamedItem>;

    fn all_scope_item_names(&self, db: &RoverDb) -> FxHashSet<SmolStr>;

    /// In most cases returns the owned directory of the mod, or some of its parent directories
    /// if there is a complex `include!` or a mod declaration with `#[path]` attribute. Note that
    /// this directory may not contain `self`.
    fn get_directory_contained_all_child_files(&self, db: &RoverDb) -> Option<FileId>;
}

impl FacadeMetaInfoRsModExt for AnyRsMod {
    fn exported_items(&self, db: &RoverDb, context: &AnyRsMod) -> Vec<NamedItem> {
        let Some(info) = mod_info(db, self) else {
            return Vec::new();
        };
        let Some(context_info) = mod_info(db, context) else {
            return Vec::new();
        };
        info.mod_data
            .get_visible_items(|it| it.is_visible_from_mod(&context_info.mod_data))
            .into_iter()
            .flat_map(|(name, per_ns)| {
                per_ns
                    .all_vis_items()
                    .into_iter()
                    .flat_map(|(vis_item, namespace)| vis_item.to_psi(db, &info, namespace))
                    .map(move |item| NamedItem {
                        name: name.clone(),
                        item,
                    })
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    fn all_scope_item_names(&self, db: &RoverDb) -> FxHashSet<SmolStr> {
        let Some(info) = mod_info(db, self) else {
            return FxHashSet::default();
        };
        info.mod_data.visible_items.read().keys().cloned().collect()
    }

    fn get_directory_contained_all_child_files(&self, db: &RoverDb) -> Option<FileId> {
        let info = mod_info(db, self)?;
        let directory = info.mod_data.directory_contained_all_child_files()?;
        db.vfs().exists(directory).then_some(directory)
    }
}

fn mod_info(db: &RoverDb, mod_: &AnyRsMod) -> Option<RsModInfo> {
    get_mod_info(db, &AnyRsItemsOwner::from(mod_.clone()))
}

impl PerNs {
    fn all_vis_items(&self) -> Vec<(VisItem, Namespace)> {
        let with_ns = |items: &[VisItem], ns: Namespace| {
            items
                .iter()
                .map(move |it| (it.clone(), ns))
                .collect::<Vec<_>>()
        };
        let mut result = with_ns(&self.types, Namespace::Types);
        result.extend(with_ns(&self.values, Namespace::Values));
        result.extend(with_ns(&self.macros, Namespace::Macros));
        result
    }
}

impl CrateDefMap {
    pub fn has_transitive_glob_import(
        &self,
        db: &RoverDb,
        source: &AnyRsMod,
        target: &AnyRsMod,
    ) -> bool {
        let Some(source_mod_data) = self.get_mod_data_rs_mod(db, source) else {
            return false;
        };
        let Some(target_mod_data) = self.get_mod_data_rs_mod(db, target) else {
            return false;
        };
        self.glob_import_graph
            .read()
            .has_transitive_glob_import(&source_mod_data, &target_mod_data)
    }
}

/// May be useful for type inference.
pub fn get_recursion_limit(db: &RoverDb, element: &AnyRsElement) -> i32 {
    let default_limit = DEFAULT_RECURSION_LIMIT as i32;
    let Some(mod_) = element.containing_mod(db) else {
        return default_limit;
    };
    match mod_info(db, &mod_) {
        Some(info) => info.def_map.recursion_limit(),
        None => default_limit,
    }
}
