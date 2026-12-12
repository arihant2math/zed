//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/utils/import/ImportCandidatesCollector.kt

use std::cell::OnceCell;
use std::fmt;
use std::hash::BuildHasher;
use std::sync::Arc;

use indexmap::IndexMap;
use parking_lot::{Mutex, RwLock};
use rover_base::ids::CratePersistentId;
use rover_base::openapiext::Testmark;
use rover_base::settings::{ExclusionType, RsCodeInsightSettings, RsProjectCodeInsightSettings};
use rover_base::stdext::MultiMap;
use rover_cargo::project::workspace::PackageOrigin;
use rover_cargo::toolchain::RustChannel;
use rover_cargo::util::AutoInjectedCrates;
use rover_db::{CacheKey, CacheNs, Deps, RoverDb};
use rover_syntax::generated::nodes::{RsPath, RsTraitItem};
use rover_syntax::literal::escape_identifier_if_needed;
use rustc_hash::{FxBuildHasher, FxHashMap, FxHashSet};
use smol_str::SmolStr;

use crate::crate_::{Crate, CrateGraphService, CrateGraphServiceExt};
use crate::import::{
    ExternCrateImportInfo, ImportCandidate, ImportContext, ImportInfo, LocalImportInfo, Type,
};
use crate::psi::RsStability;
use crate::psi::element::{
    AnyRsElement, AnyRsMod, AnyRsNamedElement, FromPsiNode, PsiNode, RsElement,
};
use crate::psi::ext::{
    AnyRsAbstractable, AnyRsOuterAttributeOwner, AnyRsQualifiedNamedElement, RsAbstractableExt,
    RsAbstractableOwner, RsDocAndAttributeOwnerExt, RsElementExt, RsFunctionExt, RsMod,
    RsNamedElement, RsReferenceElement, filter_in_scope,
};
use crate::psi::rs_code_fragment_factory::RsCodeFragmentFactory;
use crate::psi::rs_file::Attributes;
use crate::resolve::AnyScopeEntry;
use crate::resolve::ref_::{
    AnyDotExprResolveVariant, MethodResolveVariant, RsPathReferenceImplExt,
};
use crate::resolve::scope_entry::{Namespace, ScopeEntry};
use crate::resolve::{RsResolveProcessorBase, TraitImplSource};
use crate::resolve2::{
    CrateDefMap, ModData, ModPath, PerNs, RsModInfo, VisItem, Visibility, get_mod_info,
};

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
        let items_paths = get_all_mod_paths(db, context)
            .iter()
            .flat_map(|it| get_all_item_paths_in_mod(context, it, target_name))
            .collect();
        convert_to_candidates(db, context, items_paths, false)
    }

    /// `sort_matching` keeps the names matching the completion prefix, sorted by relevance
    /// (IntelliJ's `PrefixMatcher.sortMatching`).
    pub fn get_completion_candidates(
        db: &RoverDb,
        context: &ImportContext,
        sort_matching: impl FnOnce(&FxHashSet<SmolStr>) -> Vec<SmolStr>,
        processed_elements: &MultiMap<SmolStr, AnyRsElement>,
    ) -> Vec<ImportCandidate> {
        let mod_paths = get_all_mod_paths(db, context);
        let all_names: FxHashSet<SmolStr> = mod_paths
            .iter()
            .flat_map(|it| {
                it.mod_
                    .visible_items
                    .read()
                    .keys()
                    .cloned()
                    .collect::<Vec<_>>()
            })
            .collect();
        let name_to_priority: FxHashMap<SmolStr, usize> = sort_matching(&all_names)
            .into_iter()
            .enumerate()
            .map(|(index, name)| (name, index))
            .collect();
        let items_paths = mod_paths
            .iter()
            .flat_map(|it| {
                get_all_item_paths_in_mod_matching(context, it, |name| {
                    name_to_priority.contains_key(name)
                })
            })
            .collect();
        let mut candidates: Vec<ImportCandidate> =
            convert_to_candidates(db, context, items_paths, false)
                .into_iter()
                // Needed in addition to `has_visible_item_in_root_scope` because of local imports.
                .filter(|it| {
                    let item = AnyRsElement::from(it.item.clone());
                    !processed_elements.get(it.item_name()).contains(&item)
                })
                .collect();
        candidates.sort_by_key(|it| name_to_priority.get(it.item_name()).copied());
        candidates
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
        let sources: Vec<TraitImplSource> = resolved_methods
            .iter()
            .map(|it| it.source.clone())
            .collect();
        ImportCandidatesCollector::get_trait_import_candidates(db, scope, &sources)
    }

    pub fn get_trait_import_candidates(
        db: &RoverDb,
        scope: &impl RsElement,
        sources: &[TraitImplSource],
    ) -> Option<Vec<ImportCandidate>> {
        let traits = ImportCandidatesCollector::collect_traits_to_import(db, scope, sources)?;
        let traits_paths: FxHashSet<ModPath> =
            traits.iter().filter_map(|it| as_mod_path(db, it)).collect();

        let Some(context) = ImportContext::from_rs_element(db, scope, Type::AutoImport, None)
        else {
            return Some(Vec::new());
        };
        let items_paths = get_all_mod_paths(db, &context)
            .iter()
            .flat_map(|it| get_traits_paths_in_mod(&context, it, &traits_paths))
            .collect();
        Some(convert_to_candidates(db, &context, items_paths, true))
    }

    fn collect_traits_to_import(
        db: &RoverDb,
        scope: &impl RsElement,
        sources: &[TraitImplSource],
    ) -> Option<Vec<PsiNode<RsTraitItem>>> {
        let mut traits = Vec::new();
        for source in sources {
            if source.is_inherent() {
                return None;
            }
            traits.extend(source.required_trait_in_scope(db));
        }
        if filter_in_scope(db, traits.iter().cloned(), scope).is_empty() {
            Some(traits)
        } else {
            None
        }
    }

    /// Filters out the methods of traits that can't be imported into `context`.
    pub fn filter_accessible_traits<'a>(
        db: &'a RoverDb,
        context: &impl RsElement,
        processor: Box<dyn RsResolveProcessorBase<AnyScopeEntry> + 'a>,
    ) -> Box<dyn RsResolveProcessorBase<AnyScopeEntry> + 'a> {
        Box::new(AccessibleTraitsFilter::new(db, context, processor))
    }

    /// [`ImportCandidatesCollector::filter_accessible_traits`] for the processors of method
    /// completion variants.
    pub fn filter_accessible_traits_dot_expr<'a>(
        db: &'a RoverDb,
        context: &impl RsElement,
        processor: Box<dyn RsResolveProcessorBase<AnyDotExprResolveVariant> + 'a>,
    ) -> Box<dyn RsResolveProcessorBase<AnyDotExprResolveVariant> + 'a> {
        Box::new(AccessibleTraitsFilter::new(db, context, processor))
    }

    fn get_import_candidates_rs_qualified_named_element(
        db: &RoverDb,
        context: &ImportContext,
        target: &AnyRsQualifiedNamedElement,
    ) -> Vec<ImportCandidate> {
        let name = match target {
            AnyRsQualifiedNamedElement::File(file) => file.mod_name(db),
            _ => target.name(db),
        };
        let Some(name) = name else {
            return Vec::new();
        };
        ImportCandidatesCollector::get_import_candidates(db, context, &name)
            .into_iter()
            .filter(|it| it.item == *target)
            .collect()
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

const ACCESSIBLE_TRAIT_PATHS: CacheNs = CacheNs::new("ACCESSIBLE_TRAIT_PATHS");

/// How many sets of trait paths [`recent_trait_paths`] keeps.
const ACCESSIBLE_TRAIT_PATHS_CAPACITY: usize = 16;

/// The trait paths computed for the contexts completion was invoked in recently, the most
/// recently used last. Entries are keyed by the def maps they were computed from, which are
/// replaced on every change of their crates.
#[derive(Default)]
struct RecentTraitPaths(Mutex<Vec<(u64, Arc<FxHashSet<ModPath>>)>>);

/// The trait paths cached under `key`, computed by `compute` if absent.
fn recent_trait_paths(
    db: &RoverDb,
    key: u64,
    compute: impl FnOnce() -> FxHashSet<ModPath>,
) -> Arc<FxHashSet<ModPath>> {
    let recent = db.cached(
        CacheKey::project(ACCESSIBLE_TRAIT_PATHS),
        Deps::CARGO,
        || Arc::new(RecentTraitPaths::default()),
    );
    {
        let mut entries = recent.0.lock();
        if let Some(index) = entries.iter().position(|(it, _)| *it == key) {
            let entry = entries.remove(index);
            let paths = entry.1.clone();
            entries.push(entry);
            return paths;
        }
    }
    let paths = Arc::new(compute());
    let mut entries = recent.0.lock();
    if entries.len() >= ACCESSIBLE_TRAIT_PATHS_CAPACITY {
        entries.remove(0);
    }
    entries.push((key, paths.clone()));
    paths
}

/// The paths of all traits that can be imported into a context, and of the traits already
/// imported into it.
struct AccessibleTraitPaths {
    /// The traits reachable through the paths of other crates, the same for every mod of a
    /// crate (only public items of other crates are visible).
    of_other_crates: Arc<FxHashSet<ModPath>>,
    /// The traits reachable through the paths of the crate of the context. Visibility only
    /// depends on the path of the mod, so these are the same for all local scopes of a mod.
    of_crate: Arc<FxHashSet<ModPath>>,
    imported: FxHashSet<ModPath>,
}

impl AccessibleTraitPaths {
    fn new(db: &RoverDb, context: &ImportContext) -> AccessibleTraitPaths {
        let excluded_paths = get_excluded_paths(db, true);
        let def_map = context.root_def_map();
        let crate_ = def_map.crate_;
        let mut mod_data = context.root_mod_data();
        while let Some(parent) = &mod_data.context {
            mod_data = parent;
        }
        let trait_paths = |of_crate: bool| {
            get_mod_paths(db, context, |it| (it == crate_) == of_crate)
                .iter()
                .flat_map(|it| get_all_traits_paths_in_mod(context, it, &excluded_paths))
                .collect()
        };
        let of_other_crates = recent_trait_paths(
            db,
            FxBuildHasher.hash_one((false, def_map.timestamp, &excluded_paths)),
            || trait_paths(false),
        );
        let of_crate = recent_trait_paths(
            db,
            FxBuildHasher.hash_one((
                true,
                def_map.timestamp,
                mod_data.timestamp,
                &mod_data.path,
                &excluded_paths,
            )),
            || trait_paths(true),
        );
        let mut paths = AccessibleTraitPaths {
            of_other_crates,
            of_crate,
            imported: FxHashSet::default(),
        };
        // Suggest methods from excluded traits which are already imported.
        let imported: Vec<ModPath> = context
            .root_mod_data()
            .visible_items
            .read()
            .values()
            .flat_map(|per_ns| {
                per_ns
                    .types
                    .into_iter()
                    .filter(|it| it.is_trait)
                    .map(|it| it.path)
            })
            .filter(|it| !paths.contains(it))
            .collect();
        paths.imported.extend(imported);
        paths
    }

    fn contains(&self, path: &ModPath) -> bool {
        self.of_crate.contains(path)
            || self.of_other_crates.contains(path)
            || self.imported.contains(path)
    }
}

/// A scope entry that may be a method requiring its trait to be in scope.
trait TraitSourceEntry: ScopeEntry {
    fn method_source(&self) -> Option<&TraitImplSource>;
}

impl TraitSourceEntry for AnyScopeEntry {
    fn method_source(&self) -> Option<&TraitImplSource> {
        None
    }
}

impl TraitSourceEntry for AnyDotExprResolveVariant {
    fn method_source(&self) -> Option<&TraitImplSource> {
        match self {
            AnyDotExprResolveVariant::Method(method) => Some(&method.source),
            AnyDotExprResolveVariant::Field(_) => None,
        }
    }
}

/// The paths of all traits importable into a context, and the context itself.
type AccessibleTraits = Option<(AccessibleTraitPaths, ImportContext)>;

struct AccessibleTraitsFilter<'a, T: ScopeEntry> {
    db: &'a RoverDb,
    context: Option<AnyRsElement>,
    traits: OnceCell<AccessibleTraits>,
    original: Box<dyn RsResolveProcessorBase<T> + 'a>,
}

impl<'a, T: ScopeEntry> AccessibleTraitsFilter<'a, T> {
    fn new(
        db: &'a RoverDb,
        context: &impl RsElement,
        original: Box<dyn RsResolveProcessorBase<T> + 'a>,
    ) -> Self {
        AccessibleTraitsFilter {
            db,
            context: AnyRsElement::from_psi_node(context.psi()),
            traits: OnceCell::new(),
            original,
        }
    }

    fn accessible_traits(&self) -> &AccessibleTraits {
        self.traits.get_or_init(|| {
            let db = self.db;
            let context = self.context.as_ref()?;
            let import_context = ImportContext::from_rs_element(db, context, Type::Other, None)?;
            let trait_paths = AccessibleTraitPaths::new(db, &import_context);
            Some((trait_paths, import_context))
        })
    }

    fn filter(&self, source: &TraitImplSource) -> bool {
        let Some(trait_) = source.required_trait_in_scope(self.db) else {
            return true;
        };
        // Optimized version of `get_trait_import_candidates(context, [source]).is_not_empty()`.
        let Some(trait_path) = as_mod_path(self.db, &trait_) else {
            return true;
        };
        let Some((trait_paths, import_context)) = self.accessible_traits() else {
            return true;
        };
        // Local traits are not filtered out.
        if trait_path.parent() == import_context.root_mod_data().path {
            return true;
        }
        trait_paths.contains(&trait_path)
    }
}

impl<T: TraitSourceEntry> RsResolveProcessorBase<T> for AccessibleTraitsFilter<'_, T> {
    fn process(&mut self, entry: T) -> bool {
        if let Some(source) = entry.method_source()
            && !self.filter(source)
        {
            return false;
        }
        self.original.process(entry)
    }

    fn names(&self) -> Option<&FxHashSet<SmolStr>> {
        self.original.names()
    }
}

fn convert_to_candidates(
    db: &RoverDb,
    context: &ImportContext,
    items_paths: Vec<ItemUsePath>,
    used_for_method: bool,
) -> Vec<ImportCandidate> {
    let excluded_paths = get_excluded_paths(db, used_for_method);
    let mut grouped: IndexMap<ItemWithNamespace, Vec<ItemUsePath>, FxBuildHasher> =
        IndexMap::default();
    for path in filter_for_single_root_item(items_paths, context) {
        grouped
            .entry(path.to_item_with_namespace())
            .or_default()
            .push(path);
    }

    let hides_unstable_items = hides_unstable_stdlib_items(db, &context.root_mod);
    let mut candidates = Vec::new();
    let mut seen: FxHashSet<(AnyRsQualifiedNamedElement, String)> = FxHashSet::default();
    for (item, paths) in grouped {
        let paths = filter_for_single_item(paths, &item);
        let items_psi = filter_by_namespace(
            db,
            item.to_psi(db, &context.root_info)
                .iter()
                .filter_map(|it| it.cast::<AnyRsQualifiedNamedElement>())
                .collect(),
            context,
        );
        // The cartesian product of `items_psi` and `paths`.
        for item_psi in &items_psi {
            for path in &paths {
                let import_info = create_import_info(context, path);
                let use_path = import_info.use_path();
                let is_root_path_resolved = is_root_path_resolved(db, context, use_path);
                let is_useful = !matches!(item_psi, AnyRsQualifiedNamedElement::TraitItem(_))
                    || is_useful_trait_import(db, context, use_path);
                let is_unstable = hides_unstable_items && is_unstable_stdlib_item(db, item_psi);
                let is_excluded = excluded_paths
                    .iter()
                    .any(|excluded_path| matches_excluded_path(use_path, excluded_path));
                // Items belonging to multiple namespaces (e.g. unit structs) are deduplicated.
                if !is_useful
                    || is_unstable
                    || is_excluded
                    || !seen.insert((item_psi.clone(), use_path.to_owned()))
                {
                    continue;
                }
                candidates.push(ImportCandidate::new(
                    item_psi.clone(),
                    path.path.clone(),
                    path.crate_.clone(),
                    import_info,
                    is_root_path_resolved,
                ));
            }
        }
    }
    candidates.sort();
    candidates
}

/// Whether the toolchain of `context_mod` is stable or beta, so unstable stdlib items can't be used.
fn hides_unstable_stdlib_items(db: &RoverDb, context_mod: &AnyRsMod) -> bool {
    context_mod
        .cargo_project(db)
        .and_then(|project| Some(project.rustc_info()?.version.as_ref()?.channel))
        .is_some_and(|channel| matches!(channel, RustChannel::Stable | RustChannel::Beta))
}

fn is_unstable_stdlib_item(db: &RoverDb, item: &AnyRsQualifiedNamedElement) -> bool {
    let Some(owner) = item.cast::<AnyRsOuterAttributeOwner>() else {
        return false;
    };
    owner.containing_crate(db).origin() == PackageOrigin::Stdlib
        && owner.query_attributes(db).stability(db) == Some(RsStability::Unstable)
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

impl ModUsePath {
    fn child_path(&self, name: &SmolStr) -> Vec<SmolStr> {
        let mut path = self.path.clone();
        path.push(name.clone());
        path
    }
}

impl fmt::Display for ModUsePath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.path.join("::"))
    }
}

fn get_all_mod_paths(db: &RoverDb, context: &ImportContext) -> Vec<ModUsePath> {
    get_mod_paths(db, context, |_| true)
}

/// The paths of the mods reachable from the roots of the crates accepted by `roots`.
fn get_mod_paths(
    db: &RoverDb,
    context: &ImportContext,
    roots: impl Fn(CratePersistentId) -> bool,
) -> Vec<ModUsePath> {
    let crate_graph = db.crate_graph();
    let def_maps = get_initial_def_maps_to_search(db, context.root_def_map(), &*crate_graph);
    let explicit_crates: FxHashSet<CratePersistentId> = def_maps
        .explicit
        .iter()
        .map(|(_, def_map)| def_map.crate_)
        .collect();
    let mut result = Vec::new();
    for (crate_name, def_map) in def_maps.all.iter().filter(|(_, it)| roots(it.crate_)) {
        let filter_crate = |crate_: CratePersistentId| {
            crate_ == def_map.crate_ || !explicit_crates.contains(&crate_)
        };
        let Some(crate_) = crate_graph.find_crate_by_id(db, def_map.crate_) else {
            continue;
        };
        let root_path = ModUsePath {
            path: vec![crate_name.clone()],
            crate_,
            mod_: def_map.root.clone(),
            need_extern_crate: !explicit_crates.contains(&def_map.crate_),
        };
        visit_visible_modules(context, root_path, filter_crate, |it| result.push(it));
    }
    result
}

/// Breadth-first search using the visible items of mods as edges.
#[allow(clippy::mutable_key_type)]
fn visit_visible_modules(
    context: &ImportContext,
    root_path: ModUsePath,
    filter_crate: impl Fn(CratePersistentId) -> bool,
    mut processor: impl FnMut(ModUsePath),
) {
    let mut visited: FxHashSet<Arc<ModData>> = FxHashSet::default();
    visited.insert(root_path.mod_.clone());
    let mut paths_current = vec![root_path];
    while !paths_current.is_empty() {
        let mut paths_next = Vec::new();
        for path_current in paths_current {
            let paths_to_children = find_paths_to_modules_in_scope(context, &path_current);
            processor(path_current);
            for path_next in paths_to_children {
                if filter_crate(path_next.mod_.crate_) && !visited.contains(&path_next.mod_) {
                    paths_next.push(path_next);
                }
            }
        }
        visited.extend(paths_next.iter().map(|it| it.mod_.clone()));
        paths_current = paths_next;
    }
}

fn find_paths_to_modules_in_scope(context: &ImportContext, path: &ModUsePath) -> Vec<ModUsePath> {
    let entries: Vec<(SmolStr, PerNs)> = path
        .mod_
        .visible_items
        .read()
        .entries()
        .map(|(name, per_ns)| (name.clone(), per_ns))
        .collect();
    entries
        .into_iter()
        .filter_map(|(name, per_ns)| {
            let child_mod = single_or_none(
                per_ns
                    .types
                    .iter()
                    .filter(|it| it.is_mod_or_enum && check_visibility(context, it, &path.mod_)),
            )?;
            let child_mod_data = context
                .root_def_map()
                .try_cast_to_mod_data(child_mod, None)?;
            Some(ModUsePath {
                path: path.child_path(&name),
                mod_: child_mod_data,
                ..path.clone()
            })
        })
        .collect()
}

/// The only element of `iter`, or `None` if it is empty or has several elements.
fn single_or_none<T>(mut iter: impl Iterator<Item = T>) -> Option<T> {
    let first = iter.next()?;
    iter.next().is_none().then_some(first)
}

struct InitialDefMaps<'a> {
    /// Crates which are available as-is, without an additional `extern crate`. `core` is not
    /// included even though it is available as-is, since `std` should be used instead.
    explicit: Vec<(SmolStr, &'a CrateDefMap)>,
    /// All crates which items can be imported from.
    all: Vec<(SmolStr, &'a CrateDefMap)>,
}

/// Other stdlib crates such as `proc_macro`, `test` and `unwind` are available only with an
/// explicit `extern crate`.
const ADDITIONAL_STDLIB_DEPENDENCIES: [&str; 2] = ["core", "alloc"];

fn get_initial_def_maps_to_search<'a>(
    db: &RoverDb,
    def_map: &'a CrateDefMap,
    crate_graph: &dyn CrateGraphService,
) -> InitialDefMaps<'a> {
    let extern_prelude: Vec<(SmolStr, CratePersistentId)> = def_map
        .extern_prelude
        .read()
        .iter()
        .map(|(name, crate_)| (name.clone(), *crate_))
        .collect();
    let has_std = extern_prelude
        .iter()
        .any(|(name, _)| name == AutoInjectedCrates::STD);
    let extern_prelude_adjusted: Vec<(SmolStr, CratePersistentId)> = extern_prelude
        .into_iter()
        .filter(|(name, _)| !has_std || name != AutoInjectedCrates::CORE)
        .collect();

    let mut names_by_crate: IndexMap<CratePersistentId, Vec<SmolStr>, FxBuildHasher> =
        IndexMap::default();
    for (name, crate_) in &extern_prelude_adjusted {
        names_by_crate
            .entry(*crate_)
            .or_default()
            .push(name.clone());
    }
    let dependencies = names_by_crate.into_iter().filter_map(|(crate_, names)| {
        let dependency = def_map.get_def_map(crate_)?;
        // If the crate is imported by `extern crate` with an alias, the alias is used. If there
        // are multiple aliases, any of them is chosen.
        let name = if names.len() == 1 {
            names[0].clone()
        } else {
            names
                .iter()
                .find(|it| **it != dependency.meta_data.name)
                .unwrap_or(&names[0])
                .clone()
        };
        Some((name, dependency))
    });

    let additional_stdlib_dependencies = ADDITIONAL_STDLIB_DEPENDENCIES.iter().filter_map(|name| {
        let dependency = def_map.direct_dependencies_def_maps.get(*name)?;
        let is_usable = !extern_prelude_adjusted.iter().any(|(it, _)| it == name)
            && crate_graph
                .find_crate_by_id(db, dependency.crate_)
                .is_some_and(|it| it.origin() == PackageOrigin::Stdlib)
            && can_use_crate(def_map.stdlib_attributes, name);
        is_usable.then(|| (SmolStr::new(name), &**dependency))
    });

    let explicit: Vec<(SmolStr, &CrateDefMap)> = std::iter::once((SmolStr::new("crate"), def_map))
        .chain(dependencies)
        .collect();
    let all = explicit
        .iter()
        .cloned()
        .chain(additional_stdlib_dependencies)
        .collect();
    InitialDefMaps { explicit, all }
}

fn can_use_crate(attributes: Attributes, crate_: &str) -> bool {
    attributes.can_use_stdlib_crate(crate_)
}

/// Checks that the import is visible and is not a private reexport. Private reexports are not
/// used in order not to generate code like `use crate::HashSet;`.
fn check_visibility(context: &ImportContext, vis_item: &VisItem, mod_data: &ModData) -> bool {
    let visibility = &vis_item.visibility;
    if !visibility.is_visible_from_mod(context.root_mod_data()) {
        return false;
    }
    if let Visibility::Restricted(in_mod) = visibility {
        let is_private = std::ptr::eq(in_mod.as_ptr(), mod_data);
        let is_explicitly_declared =
            !vis_item.is_crate_root() && vis_item.containing_mod() == mod_data.path;
        if is_private && !is_explicitly_declared {
            IGNORE_PRIVATE_IMPORT_IN_PARENT_MOD.hit();
            return false;
        }
    }
    true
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
    context: &ImportContext,
    mod_path: &ModUsePath,
    item_name_filter: impl Fn(&str) -> bool,
) -> Vec<ItemUsePath> {
    let entries: Vec<(SmolStr, PerNs)> = mod_path
        .mod_
        .visible_items
        .read()
        .entries()
        .filter(|(name, _)| item_name_filter(name))
        .map(|(name, per_ns)| (name.clone(), per_ns))
        .collect();
    entries
        .iter()
        .flat_map(|(name, per_ns)| get_per_ns_paths(context, mod_path, per_ns, name))
        .collect()
}

fn get_all_item_paths_in_mod(
    context: &ImportContext,
    mod_path: &ModUsePath,
    item_name: &str,
) -> Vec<ItemUsePath> {
    let per_ns = mod_path.mod_.visible_items.read().get(item_name);
    match per_ns {
        Some(per_ns) => get_per_ns_paths(context, mod_path, &per_ns, item_name),
        None => Vec::new(),
    }
}

fn get_per_ns_paths(
    context: &ImportContext,
    mod_path: &ModUsePath,
    per_ns: &PerNs,
    name: &str,
) -> Vec<ItemUsePath> {
    let name = SmolStr::new(name);
    let mut result = Vec::new();
    for (vis_items, namespace) in per_ns.get_vis_items_by_namespace() {
        for vis_item in vis_items {
            if check_visibility(context, vis_item, &mod_path.mod_)
                && (context.type_ == Type::Other
                    || !has_visible_item_in_root_scope(context, &name, namespace))
            {
                result.push(ItemUsePath {
                    path: mod_path.child_path(&name),
                    crate_: mod_path.crate_.clone(),
                    item: vis_item.clone(),
                    namespace,
                    need_extern_crate: mod_path.need_extern_crate,
                });
            }
        }
    }
    result
}

fn has_visible_item_in_root_scope(
    context: &ImportContext,
    name: &str,
    namespace: Namespace,
) -> bool {
    let per_ns = context
        .root_def_map()
        .resolve_name_in_module(context.root_mod_data(), name, true);
    !per_ns.get_vis_items(namespace).is_empty()
}

/// The paths to `traits` in the scope of `mod_path`.
fn get_traits_paths_in_mod(
    context: &ImportContext,
    mod_path: &ModUsePath,
    traits: &FxHashSet<ModPath>,
) -> Vec<ItemUsePath> {
    let entries: Vec<(SmolStr, PerNs)> = mod_path
        .mod_
        .visible_items
        .read()
        .entries()
        .map(|(name, per_ns)| (name.clone(), per_ns))
        .collect();
    entries
        .into_iter()
        .flat_map(|(name, per_ns)| {
            per_ns
                .types
                .into_iter()
                .filter(|it| {
                    check_visibility(context, it, &mod_path.mod_) && traits.contains(&it.path)
                })
                .map(|it| ItemUsePath {
                    path: mod_path.child_path(&name),
                    crate_: mod_path.crate_.clone(),
                    item: it,
                    namespace: Namespace::Types,
                    need_extern_crate: mod_path.need_extern_crate,
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

fn get_all_traits_paths_in_mod(
    context: &ImportContext,
    mod_path: &ModUsePath,
    excluded_paths: &[String],
) -> Vec<ModPath> {
    let entries: Vec<(SmolStr, PerNs)> = mod_path
        .mod_
        .visible_items
        .read()
        .entries()
        .map(|(name, per_ns)| (name.clone(), per_ns))
        .collect();
    entries
        .into_iter()
        .flat_map(|(name, per_ns)| {
            per_ns
                .types
                .into_iter()
                .filter(|it| {
                    it.is_trait
                        && check_visibility(context, it, &mod_path.mod_)
                        && !is_excluded(excluded_paths, &mod_path.path, &name)
                })
                .map(|it| it.path)
                .collect::<Vec<_>>()
        })
        .collect()
}

/// Whether `mod_path::name` is one of `excluded_paths`.
fn is_excluded(excluded_paths: &[String], mod_path: &[SmolStr], name: &str) -> bool {
    !excluded_paths.is_empty()
        && excluded_paths.contains(&format!("{}::{name}", mod_path.join("::")))
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct ItemWithNamespace {
    path: ModPath,
    is_mod_or_enum: bool,
    namespace: Namespace,
}

impl ItemWithNamespace {
    fn to_psi(&self, db: &RoverDb, info: &RsModInfo) -> Vec<AnyRsNamedElement> {
        VisItem::new(
            self.path.clone(),
            Visibility::Public,
            self.is_mod_or_enum,
            false,
            true,
        )
        .to_psi(db, info, self.namespace)
    }
}

impl fmt::Display for ItemWithNamespace {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({:?})", self.path, self.namespace)
    }
}

fn filter_for_single_item(paths: Vec<ItemUsePath>, item: &ItemWithNamespace) -> Vec<ItemUsePath> {
    let mut by_crate: IndexMap<Option<CratePersistentId>, Vec<ItemUsePath>, FxBuildHasher> =
        IndexMap::default();
    for path in filter_for_single_crate(paths, item.path.crate_) {
        by_crate.entry(path.crate_.id()).or_default().push(path);
    }
    by_crate
        .into_values()
        .flat_map(filter_shortest_path)
        .collect()
}

/// If the crate of the item is accessible, paths through other crates are ignored. The exception
/// is an item declared in `core` and reexported in `std`: the `std` path is used.
fn filter_for_single_crate(
    paths: Vec<ItemUsePath>,
    item_crate: CratePersistentId,
) -> Vec<ItemUsePath> {
    let std_paths: Vec<ItemUsePath> = paths
        .iter()
        .filter(|it| it.crate_.norm_name() == AutoInjectedCrates::STD)
        .cloned()
        .collect();
    if !std_paths.is_empty() {
        return std_paths;
    }
    let item_crate_paths: Vec<ItemUsePath> = paths
        .iter()
        .filter(|it| it.crate_.id() == Some(item_crate))
        .cloned()
        .collect();
    if !item_crate_paths.is_empty() {
        return item_crate_paths;
    }
    paths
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
    paths: Vec<ItemUsePath>,
    context: &ImportContext,
) -> Vec<ItemUsePath> {
    if paths.len() <= 1 || !paths.iter().all(|it| it.item.is_mod_or_enum) {
        return paths;
    }
    if context.type_ == Type::Completion {
        return paths;
    }
    let Some(segments) = context
        .path_info
        .as_ref()
        .and_then(|it| it.next_segments.as_ref())
    else {
        return paths;
    };
    let mut grouped: IndexMap<PerNs, Vec<ItemUsePath>, FxBuildHasher> = IndexMap::default();
    for path in &paths {
        let Some(per_ns) = resolve_root_path(context.root_def_map(), path, segments) else {
            return paths;
        };
        grouped.entry(per_ns).or_default().push(path.clone());
    }
    let mut result = Vec::new();
    for (per_ns, group) in grouped {
        let Some(crate_) = single_crate(&per_ns) else {
            return paths;
        };
        result.extend(filter_for_single_crate(group, crate_));
    }
    result
}

fn single_crate(per_ns: &PerNs) -> Option<CratePersistentId> {
    let crates: FxHashSet<CratePersistentId> = per_ns
        .types
        .iter()
        .chain(&per_ns.values)
        .chain(&per_ns.macros)
        .map(VisItem::crate_)
        .collect();
    single_or_none(crates.into_iter())
}

/// ```text
/// mod1::mod2::Item
///       ~~~~~~~~~~ segments
/// ~~~~ path
/// ```
fn resolve_root_path(
    def_map: &CrateDefMap,
    path: &ItemUsePath,
    segments: &[SmolStr],
) -> Option<PerNs> {
    let mut per_ns = PerNs::types(path.item.clone());
    for segment in segments {
        let vis_item = single_or_none(
            per_ns
                .types
                .iter()
                .filter(|it| !it.visibility.is_invisible()),
        )?;
        let mod_data = def_map.try_cast_to_mod_data(vis_item, None)?;
        per_ns = mod_data.get_visible_item(segment);
    }
    Some(per_ns)
}

fn filter_by_namespace(
    db: &RoverDb,
    elements: Vec<AnyRsQualifiedNamedElement>,
    context: &ImportContext,
) -> Vec<AnyRsQualifiedNamedElement> {
    let Some(path_info) = &context.path_info else {
        return elements;
    };
    elements
        .into_iter()
        .filter(|it| {
            (path_info.namespace_filter)(db, it)
                && check_proc_macro_type(db, it, path_info.parent_is_meta_item)
        })
        .collect()
}

/// Outside of attributes, only function-like procedural macros can be imported. Attribute and
/// derive procedural macros are checked by the namespace filter of the path.
pub fn check_proc_macro_type(
    db: &RoverDb,
    element: &AnyRsQualifiedNamedElement,
    parent_is_meta_item: bool,
) -> bool {
    if parent_is_meta_item {
        return true;
    }
    match element {
        AnyRsQualifiedNamedElement::Function(function) if function.is_proc_macro_def(db) => {
            function.is_bang_proc_macro_def(db)
        }
        _ => true,
    }
}

/// Accessing associated types of a trait by the trait name (`Trait::Type`) is useless, but
/// methods can be used in UFCS, and associated functions and constants can be accessed if they
/// have `Self` in their signature.
fn is_useful_trait_import(db: &RoverDb, context: &ImportContext, use_path: &str) -> bool {
    if context
        .path_info
        .as_ref()
        .and_then(|it| it.root_path_text.as_ref())
        .is_none()
    {
        return true;
    }
    let Some(path) = create_path_with_import_added(db, context, use_path) else {
        return false;
    };
    let Some(element) = path.reference(db).and_then(|it| it.deep_resolve(db)) else {
        return false;
    };
    if element.cast::<AnyRsQualifiedNamedElement>().is_none() {
        return false;
    }
    let Some(abstractable) = element.cast::<AnyRsAbstractable>() else {
        return true;
    };
    !matches!(abstractable.owner(db), RsAbstractableOwner::Trait(_))
        || abstractable.can_be_accessed_by_trait_name(db)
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
    let mut excluded_paths = match db.try_service::<RwLock<RsCodeInsightSettings>>() {
        Some(settings) => settings.read().excluded_paths(),
        None => RsCodeInsightSettings::default_excluded_paths(),
    };
    if let Some(settings) = db.try_service::<RwLock<RsProjectCodeInsightSettings>>() {
        excluded_paths.extend(settings.read().state.excluded_paths.iter().cloned());
    }
    excluded_paths
        .into_iter()
        .filter(|it| used_for_method || it.type_ != ExclusionType::Methods)
        .map(|it| it.path)
        .collect()
}

fn is_root_path_resolved(db: &RoverDb, context: &ImportContext, use_path: &str) -> bool {
    if context.type_ == Type::Completion {
        return true;
    }
    let Some(path) = create_path_with_import_added(db, context, use_path) else {
        return false;
    };
    path.reference(db).and_then(|it| it.resolve(db)).is_some()
}

fn create_path_with_import_added(
    db: &RoverDb,
    context: &ImportContext,
    use_path: &str,
) -> Option<PsiNode<RsPath>> {
    let path_info = context.path_info.as_ref()?;
    let root_path_text = path_info.root_path_text.as_ref()?;
    let root_path_parsing_mode = path_info.root_path_parsing_mode?;
    let root_path_allowed_namespaces = path_info.root_path_allowed_namespaces?;
    RsCodeFragmentFactory::new(db).create_path_in_tmp_mod(
        root_path_text,
        &context.root_mod,
        root_path_parsing_mode,
        root_path_allowed_namespaces,
        use_path,
        None,
    )
}

fn create_import_info(context: &ImportContext, path: &ItemUsePath) -> ImportInfo {
    let crate_name = &path.path[0];
    let segments: Vec<String> = path
        .path
        .iter()
        .map(|it| escape_identifier_if_needed(it).into_owned())
        .collect();
    let root_def_map = context.root_def_map();
    if crate_name == "crate" {
        let use_path = segments.join("::");
        let use_path = if root_def_map.is_at_least_edition2018() {
            use_path
        } else {
            use_path
                .strip_prefix("crate::")
                .map(str::to_owned)
                .unwrap_or(use_path)
        };
        LocalImportInfo::new(use_path).into()
    } else {
        let need_insert_extern_crate_item = path.need_extern_crate
            || !root_def_map.is_at_least_edition2018()
                && !has_extern_crate_in_crate_root(root_def_map, crate_name);
        let crate_relative_path = segments[1..].join("::");
        let has_mod_with_same_name_as_extern_crate = context
            .root_mod_data()
            .child_modules
            .read()
            .contains_key(crate_name);
        ExternCrateImportInfo::new(
            path.crate_.clone(),
            crate_name.clone(),
            need_insert_extern_crate_item,
            &crate_relative_path,
            has_mod_with_same_name_as_extern_crate,
        )
        .into()
    }
}

fn has_extern_crate_in_crate_root(def_map: &CrateDefMap, extern_crate_name: &str) -> bool {
    let Some(extern_crate) = def_map
        .extern_prelude
        .read()
        .get(extern_crate_name)
        .copied()
    else {
        return false;
    };
    def_map.extern_crates_in_root.read().get(extern_crate_name) == Some(&extern_crate)
}

fn as_mod_path(db: &RoverDb, element: &PsiNode<RsTraitItem>) -> Option<ModPath> {
    let name = element.name(db)?;
    let containing_mod = element.containing_mod(db)?;
    let mod_info = get_mod_info(db, &containing_mod.into())?;
    Some(mod_info.mod_data.path.append(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn excluded_path_matching() {
        assert!(matches_excluded_path("foo::bar", "foo::bar"));
        assert!(!matches_excluded_path("foo::bar::baz", "foo::bar"));
        assert!(matches_excluded_path("foo::inner1", "foo::*"));
        assert!(matches_excluded_path("foo::inner1::inner2", "foo::*"));
        assert!(!matches_excluded_path("foobar::inner", "foo::*"));
    }

    #[test]
    fn single_or_none_requires_exactly_one() {
        assert_eq!(single_or_none(std::iter::empty::<i32>()), None);
        assert_eq!(single_or_none([1].into_iter()), Some(1));
        assert_eq!(single_or_none([1, 2].into_iter()), None);
    }
}
