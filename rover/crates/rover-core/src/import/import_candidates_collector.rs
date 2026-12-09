//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/utils/import/ImportCandidatesCollector.kt

use std::fmt;
use std::sync::Arc;

use rover_base::ids::CratePersistentId;
use rover_base::openapiext::Testmark;
use rover_base::stdext::MultiMap;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsPath, RsTraitItem};
use rustc_hash::FxHashSet;
use smol_str::SmolStr;

use crate::crate_::{Crate, CrateGraphService};
use crate::import::{ImportCandidate, ImportContext, ImportInfo};
use crate::psi::element::{AnyRsElement, AnyRsNamedElement, PsiNode, RsElement};
use crate::psi::ext::AnyRsQualifiedNamedElement;
use crate::psi::rs_file::Attributes;
use crate::resolve::AnyScopeEntry;
use crate::resolve::ref_::MethodResolveVariant;
use crate::resolve::scope_entry::Namespace;
use crate::resolve::{RsResolveProcessorBase, TraitImplSource};
use crate::resolve2::{CrateDefMap, ModData, ModPath, PerNs, RsModInfo, VisItem};

/// Hit when a private reexport is not used as an import path.
pub static IGNORE_PRIVATE_IMPORT_IN_PARENT_MOD: Testmark =
    Testmark::new("IgnorePrivateImportInParentMod");

/// Finds the paths by which items can be imported.
///
/// Consider we want to find an import for `func` in
/// ```text
/// fn main() {
///     func();
/// }
/// ```
/// The import has a path like `mod1::mod2::mod3::modn::func`:
/// - `mod1` is always a crate root, either of the current crate or one of its dependencies
///   (see `get_initial_def_maps_to_search`);
/// - given the candidates for `mod{n}`, the candidates for `mod{n+1}` are found among the
///   visible items of `mod{n}` (see `get_all_mod_paths`);
/// - finally, having the path `mod1::mod2::mod3::modn`, the visible items of `modn` are filtered
///   by name, giving the path `mod1::mod2::mod3::modn::func` (see `get_all_item_paths_in_mod`).
///
/// When there are multiple paths to a single item:
/// - if the item can be imported through the crate where it is declared, reexports in all other
///   crates are ignored (see `filter_for_single_crate`);
/// - if there are multiple paths in a single crate, the shortest ones are chosen (see
///   `filter_shortest_path`);
/// - private reexports are not used (see `check_visibility`).
///
/// Candidates are sorted as described in [`ImportCandidate`].
pub struct ImportCandidatesCollector;

impl ImportCandidatesCollector {
    pub fn get_import_candidates(
        db: &RoverDb,
        context: &ImportContext,
        target_name: &str,
    ) -> Vec<ImportCandidate> {
        todo!()
    }

    /// `sort_matching` keeps the names matching the completion prefix, sorted by relevance
    /// (IntelliJ's `PrefixMatcher.sortMatching`).
    pub fn get_completion_candidates(
        db: &RoverDb,
        context: &ImportContext,
        sort_matching: impl FnOnce(&FxHashSet<SmolStr>) -> Vec<SmolStr>,
        processed_elements: &MultiMap<SmolStr, AnyRsElement>,
    ) -> Vec<ImportCandidate> {
        todo!()
    }

    /// Import candidates for the traits that `resolved_methods` require: after importing any of
    /// them the method call resolves correctly.
    ///
    /// Returns `None` if there are no traits to import at all, i.e. if `resolved_methods` don't
    /// refer to any trait or if at least one of their traits is already in scope.
    pub fn get_import_candidates_rs_element(
        db: &RoverDb,
        scope: &impl RsElement,
        resolved_methods: &[MethodResolveVariant],
    ) -> Option<Vec<ImportCandidate>> {
        todo!()
    }

    pub fn get_trait_import_candidates(
        db: &RoverDb,
        scope: &impl RsElement,
        sources: &[TraitImplSource],
    ) -> Option<Vec<ImportCandidate>> {
        todo!()
    }

    fn collect_traits_to_import(
        db: &RoverDb,
        scope: &impl RsElement,
        sources: &[TraitImplSource],
    ) -> Option<Vec<PsiNode<RsTraitItem>>> {
        todo!()
    }

    /// Filters out the methods of traits that can't be imported into `context`.
    pub fn filter_accessible_traits<'a>(
        db: &'a RoverDb,
        context: &impl RsElement,
        processor: Box<dyn RsResolveProcessorBase<AnyScopeEntry> + 'a>,
    ) -> Box<dyn RsResolveProcessorBase<AnyScopeEntry> + 'a> {
        todo!()
    }

    fn get_import_candidates_rs_qualified_named_element(
        db: &RoverDb,
        context: &ImportContext,
        target: &AnyRsQualifiedNamedElement,
    ) -> Vec<ImportCandidate> {
        todo!()
    }

    pub fn find_import_candidate(
        db: &RoverDb,
        context: &ImportContext,
        target: &AnyRsQualifiedNamedElement,
    ) -> Option<ImportCandidate> {
        ImportCandidatesCollector::get_import_candidates_rs_qualified_named_element(
            db, context, target,
        )
        .into_iter()
        .next()
    }
}

fn convert_to_candidates(
    db: &RoverDb,
    context: &ImportContext,
    items_paths: Vec<ItemUsePath>,
    used_for_method: bool,
) -> Vec<ImportCandidate> {
    todo!()
}

#[derive(Clone)]
struct ModUsePath {
    path: Vec<SmolStr>,
    /// The crate of `path[0]`.
    crate_: Arc<dyn Crate>,
    /// The mod of the last segment of `path`.
    mod_: Arc<ModData>,
    need_extern_crate: bool,
}

impl fmt::Display for ModUsePath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.path.join("::"))
    }
}

fn get_all_mod_paths(db: &RoverDb, context: &ImportContext) -> Vec<ModUsePath> {
    todo!()
}

/// Breadth-first search using the visible items of mods as edges.
fn visit_visible_modules(
    db: &RoverDb,
    context: &ImportContext,
    root_path: ModUsePath,
    filter_crate: impl Fn(CratePersistentId) -> bool,
    processor: impl FnMut(ModUsePath),
) {
    todo!()
}

fn find_paths_to_modules_in_scope(
    db: &RoverDb,
    context: &ImportContext,
    path: &ModUsePath,
) -> Vec<ModUsePath> {
    todo!()
}

struct InitialDefMaps {
    /// Crates which are available as-is, without an additional `extern crate`. `core` is not
    /// included even though it is available as-is, since `std` should be used instead.
    explicit: Vec<(SmolStr, Arc<CrateDefMap>)>,
    /// All crates which items can be imported from.
    all: Vec<(SmolStr, Arc<CrateDefMap>)>,
}

/// Other stdlib crates such as `proc_macro`, `test` and `unwind` are available only with an
/// explicit `extern crate`.
const ADDITIONAL_STDLIB_DEPENDENCIES: [&str; 2] = ["core", "alloc"];

fn get_initial_def_maps_to_search(
    db: &RoverDb,
    def_map: &CrateDefMap,
    crate_graph: &dyn CrateGraphService,
) -> InitialDefMaps {
    todo!()
}

fn can_use_crate(attributes: Attributes, crate_: &str) -> bool {
    attributes.can_use_stdlib_crate(crate_)
}

/// Checks that the import is visible and is not a private reexport. Private reexports are not
/// used in order not to generate code like `use crate::HashSet;`.
fn check_visibility(
    db: &RoverDb,
    context: &ImportContext,
    vis_item: &VisItem,
    mod_data: &ModData,
) -> bool {
    todo!()
}

#[derive(Clone)]
struct ItemUsePath {
    path: Vec<SmolStr>,
    /// The crate of `path[0]`.
    crate_: Arc<dyn Crate>,
    /// The item of the last segment of `path`.
    item: VisItem,
    namespace: Namespace,
    need_extern_crate: bool,
}

impl ItemUsePath {
    fn to_item_with_namespace(&self) -> ItemWithNamespace {
        ItemWithNamespace {
            path: self.item.path.clone(),
            is_mod_or_enum: self.item.is_mod_or_enum,
            namespace: self.namespace,
        }
    }
}

impl fmt::Display for ItemUsePath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} for {}", self.path.join("::"), self.item.path)
    }
}

fn get_all_item_paths_in_mod_matching(
    db: &RoverDb,
    context: &ImportContext,
    mod_path: &ModUsePath,
    item_name_filter: impl Fn(&str) -> bool,
) -> Vec<ItemUsePath> {
    todo!()
}

fn get_all_item_paths_in_mod(
    db: &RoverDb,
    context: &ImportContext,
    mod_path: &ModUsePath,
    item_name: &str,
) -> Vec<ItemUsePath> {
    todo!()
}

fn get_per_ns_paths(
    db: &RoverDb,
    context: &ImportContext,
    mod_path: &ModUsePath,
    per_ns: &PerNs,
    name: &str,
) -> Vec<ItemUsePath> {
    todo!()
}

fn has_visible_item_in_root_scope(
    db: &RoverDb,
    context: &ImportContext,
    name: &str,
    namespace: Namespace,
) -> bool {
    todo!()
}

/// The paths to `traits` in the scope of `mod_path`.
fn get_traits_paths_in_mod(
    db: &RoverDb,
    context: &ImportContext,
    mod_path: &ModUsePath,
    traits: &FxHashSet<ModPath>,
) -> Vec<ItemUsePath> {
    todo!()
}

fn get_all_traits_paths_in_mod(
    db: &RoverDb,
    context: &ImportContext,
    mod_path: &ModUsePath,
    excluded_paths: &[String],
) -> Vec<ModPath> {
    todo!()
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct ItemWithNamespace {
    path: ModPath,
    is_mod_or_enum: bool,
    namespace: Namespace,
}

impl ItemWithNamespace {
    fn to_psi(&self, db: &RoverDb, info: &RsModInfo) -> Vec<AnyRsNamedElement> {
        todo!()
    }
}

impl fmt::Display for ItemWithNamespace {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({:?})", self.path, self.namespace)
    }
}

fn filter_for_single_item(paths: Vec<ItemUsePath>, item: &ItemWithNamespace) -> Vec<ItemUsePath> {
    todo!()
}

/// If the crate of the item is accessible, paths through other crates are ignored. The exception
/// is an item declared in `core` and reexported in `std`: the `std` path is used.
fn filter_for_single_crate(
    paths: Vec<ItemUsePath>,
    item_crate: CratePersistentId,
) -> Vec<ItemUsePath> {
    todo!()
}

/// The shortest paths of a single crate.
fn filter_shortest_path(paths: Vec<ItemUsePath>) -> Vec<ItemUsePath> {
    let Some(min_path_size) = paths.iter().map(|it| it.path.len()).min() else {
        return paths;
    };
    paths
        .into_iter()
        .filter(|it| it.path.len() == min_path_size)
        .collect()
}

/// ```text
/// error::Error
/// ~~~~~ paths = [std::error, core::error]
/// ~~~~~~~~~~~~ root path: the same item for both, so only `std::error` is kept
/// ```
fn filter_for_single_root_item(
    db: &RoverDb,
    paths: Vec<ItemUsePath>,
    context: &ImportContext,
) -> Vec<ItemUsePath> {
    todo!()
}

fn single_crate(per_ns: &PerNs) -> Option<CratePersistentId> {
    todo!()
}

/// ```text
/// mod1::mod2::Item
///       ~~~~~~~~~~ segments
/// ~~~~ path
/// ```
fn resolve_root_path(
    db: &RoverDb,
    def_map: &CrateDefMap,
    path: &ItemUsePath,
    segments: &[SmolStr],
) -> Option<PerNs> {
    todo!()
}

fn filter_by_namespace(
    db: &RoverDb,
    elements: Vec<AnyRsQualifiedNamedElement>,
    context: &ImportContext,
) -> Vec<AnyRsQualifiedNamedElement> {
    todo!()
}

/// Outside of attributes, only function-like procedural macros can be imported. Attribute and
/// derive procedural macros are checked by the namespace filter of the path.
pub fn check_proc_macro_type(
    db: &RoverDb,
    element: &AnyRsQualifiedNamedElement,
    parent_is_meta_item: bool,
) -> bool {
    todo!()
}

/// Accessing associated types of a trait by the trait name (`Trait::Type`) is useless, but
/// methods can be used in UFCS, and associated functions and constants can be accessed if they
/// have `Self` in their signature.
fn is_useful_trait_import(db: &RoverDb, context: &ImportContext, use_path: &str) -> bool {
    todo!()
}

/// `foo::bar` excludes only `foo::bar`, `foo::*` excludes `foo::inner1`, `foo::inner1::inner2`,
/// etc.
fn matches_excluded_path(use_path: &str, excluded_path: &str) -> bool {
    if excluded_path.ends_with("::*") {
        use_path.starts_with(&excluded_path[..excluded_path.len() - 1])
    } else {
        use_path == excluded_path
    }
}

fn get_excluded_paths(db: &RoverDb, used_for_method: bool) -> Vec<String> {
    todo!()
}

fn is_root_path_resolved(db: &RoverDb, context: &ImportContext, use_path: &str) -> bool {
    todo!()
}

fn create_path_with_import_added(
    db: &RoverDb,
    context: &ImportContext,
    use_path: &str,
) -> Option<PsiNode<RsPath>> {
    todo!()
}

fn create_import_info(db: &RoverDb, context: &ImportContext, path: &ItemUsePath) -> ImportInfo {
    todo!()
}

fn has_extern_crate_in_crate_root(def_map: &CrateDefMap, extern_crate_name: &str) -> bool {
    todo!()
}

fn as_mod_path(db: &RoverDb, element: &PsiNode<RsTraitItem>) -> Option<ModPath> {
    todo!()
}
