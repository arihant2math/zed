//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve2/FacadeMetaInfo.kt

use rover_db::RoverDb;
use rustc_hash::FxHashSet;
use smol_str::SmolStr;

use crate::psi::element::{AnyRsElement, AnyRsMod, AnyRsNamedElement};
use crate::resolve::scope_entry::Namespace;
use crate::resolve2::crate_def_map::{CrateDefMap, FileId, PerNs, VisItem};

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
        todo!()
    }

    fn all_scope_item_names(&self, db: &RoverDb) -> FxHashSet<SmolStr> {
        todo!()
    }

    fn get_directory_contained_all_child_files(&self, db: &RoverDb) -> Option<FileId> {
        todo!()
    }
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
        todo!()
    }
}

/// May be useful for type inference.
pub fn get_recursion_limit(db: &RoverDb, element: &AnyRsElement) -> i32 {
    todo!()
}
