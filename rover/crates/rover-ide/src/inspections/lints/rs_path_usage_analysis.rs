//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/lints/RsPathUsageAnalysis.kt

use std::sync::Arc;

use rover_core::crate_::CrateRef;
use rover_core::macros::decl::MACRO_DOLLAR_CRATE_IDENTIFIER;
use rover_core::psi::element::{AnyRsElement, PsiNode, RsNode};
use rover_core::psi::ext::RsItemsOwner;
use rover_db::{CacheKey, CacheNs, Deps, RoverDb};
use rover_syntax::generated::nodes::{RsMethodCall, RsPath, RsTraitItem, RsUseSpeck};
use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;

/// The paths and methods used in the items owner (module or block), by name, used to find
/// unused imports.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PathUsageMap {
    pub path_usages: FxHashMap<SmolStr, FxHashSet<AnyRsElement>>,
    pub unresolved_paths: FxHashSet<SmolStr>,

    pub trait_usages: FxHashSet<PsiNode<RsTraitItem>>,
    pub unresolved_methods: FxHashSet<SmolStr>,
}

/// The [`PathUsageMap`] being collected.
pub type PathUsageMapMutable = PathUsageMap;

impl PathUsageMap {
    pub fn record_path(&mut self, name: SmolStr, items: Vec<AnyRsElement>) {
        if items.is_empty() {
            self.unresolved_paths.insert(name);
        } else {
            self.path_usages.entry(name).or_default().extend(items);
        }
    }

    pub fn record_method(&mut self, method_name: SmolStr, traits: FxHashSet<PsiNode<RsTraitItem>>) {
        if traits.is_empty() {
            self.unresolved_methods.insert(method_name);
        } else {
            self.trait_usages.extend(traits);
        }
    }
}

const PATH_USAGE_KEY: CacheNs = CacheNs::new("PATH_USAGE_KEY");

pub trait RsPathUsageAnalysisExt {
    fn path_usage(&self, db: &RoverDb) -> Arc<PathUsageMap>;
}

impl<T: RsItemsOwner> RsPathUsageAnalysisExt for T {
    fn path_usage(&self, db: &RoverDb) -> Arc<PathUsageMap> {
        db.cached(
            CacheKey::new(PATH_USAGE_KEY, self.node_key()),
            Deps::PSI_ANY,
            || Arc::new(calculate_path_usages(db, self)),
        )
    }
}

fn calculate_path_usages(db: &RoverDb, owner: &impl RsItemsOwner) -> PathUsageMap {
    todo!()
}

fn handle_subtree(
    db: &RoverDb,
    root: &PsiNode<RsNode>,
    usage: &mut PathUsageMapMutable,
    crate_: &CrateRef,
) {
    todo!()
}

fn handle_element(db: &RoverDb, element: &PsiNode<RsNode>, usage: &mut PathUsageMapMutable) {
    todo!()
}

const IGNORED_USE_PATHS: [&str; 4] = ["crate", MACRO_DOLLAR_CRATE_IDENTIFIER, "self", "super"];

/// The traits whose methods `call` resolves to; `None` if the method call is not inferred.
fn get_method_required_traits(
    db: &RoverDb,
    call: &PsiNode<RsMethodCall>,
) -> Option<FxHashSet<PsiNode<RsTraitItem>>> {
    todo!()
}

/// The traits whose associated items the path expression of `path` resolves to; `None` if the
/// path is not a path expression or is not inferred.
fn get_associated_item_required_traits(
    db: &RoverDb,
    path: &PsiNode<RsPath>,
) -> Option<FxHashSet<PsiNode<RsTraitItem>>> {
    todo!()
}

/// We should collect paths only from relative use specks, that is top-level use specks
/// without `::`. E.g. we shouldn't collect such paths: `use ::{foo, bar}`.
fn is_top_level(db: &RoverDb, use_speck: &PsiNode<RsUseSpeck>) -> bool {
    todo!()
}
