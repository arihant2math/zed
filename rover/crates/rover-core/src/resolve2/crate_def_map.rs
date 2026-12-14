//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve2/CrateDefMap.kt

use std::fmt;
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, OnceLock, Weak};

use parking_lot::RwLock;
use rover_base::vfs::VfsPath;
use rover_cargo::project::settings::rust_advanced_settings::get_maximum_recursion_limit;
use rover_cargo::project::workspace::Edition;
use rover_db::RoverDb;
use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::SmallVec;
use smol_str::SmolStr;
use triomphe::ThinArc;

use crate::crate_::CratePersistentId;
use crate::psi::RsProcMacroKind;
use crate::psi::element::AnyRsMod;
use crate::psi::ext::RsMod;
use crate::psi::hardcoded_proc_macro_properties::get_hardcode_proc_macro_properties;
use crate::psi::rs_file::{Attributes, RsFile};
use crate::resolve::scope_entry::{Namespace, Namespaces};
use crate::resolve2::crate_modification_tracker::{CrateMetaData, ProcMacroCallRecord};
use crate::resolve2::def_collector::{
    DeclMacro2DefInfo, DeclMacroDefInfo, DefCollectorVisItemsExt, MacroCallLightInfo, MacroDefInfo,
    ProcMacroDefInfo, push_resolution_from_import,
};
use crate::resolve2::file_modification_tracker::FileModificationTrackerExt;
use crate::resolve2::hanging_mod_data::find_hanging_mod_data;
use crate::resolve2::mod_collector::LegacyMacros;
use crate::resolve2::path_resolution::PathResolutionDeclMacroDefInfoListExt;
use crate::resolve2::util::{GlobImportGraph, PerNsHashMap, SmartListMap};
use rover_base::stdext::HashCode;

pub use rover_base::ids::FileId;

/// The `tracing` target of name resolution.
pub(crate) const RESOLVE_LOG: &str = "org.rust.resolve2";

/// A process-wide monotonic stamp, used to tell apart successively built `DefMap`s and
/// `ModData`s (IntelliJ `System.nanoTime()`).
pub(crate) fn next_timestamp() -> i64 {
    static NEXT_TIMESTAMP: AtomicI64 = AtomicI64::new(0);
    NEXT_TIMESTAMP.fetch_add(1, Ordering::Relaxed)
}

pub struct CrateDefMap {
    pub crate_: CratePersistentId,
    pub root: Arc<ModData>,

    /// Used only by `extern crate crate_name;` declarations.
    pub direct_dependencies_def_maps: FxHashMap<SmolStr, Arc<CrateDefMap>>,
    all_dependencies_def_maps: FxHashMap<CratePersistentId, Arc<CrateDefMap>>,
    pub meta_data: CrateMetaData,
    /// Equal to `root.macro_index.single()`.
    pub root_mod_macro_index: i32,
    /// Attributes of the root module.
    pub stdlib_attributes: Attributes,
    /// <https://doc.rust-lang.org/reference/attributes/limits.html#the-recursion_limit-attribute>
    pub recursion_limit_raw: i32,
    /// Only for debug.
    pub crate_description: String,

    /// The prelude module for this crate. See `inject_prelude`.
    pub prelude: RwLock<Option<Arc<ModData>>>,

    /// It is needed at least to handle `extern crate name as alias;`. Values are crates of
    /// `self` or of [`CrateDefMap::get_def_map`]-reachable dependencies (`extern crate self`
    /// makes a def map refer to itself, so crates are stored by id).
    pub extern_prelude: RwLock<FxHashMap<SmolStr, CratePersistentId>>,

    /// `extern crate` declarations in the crate root. Needed only for the 2015 edition.
    pub extern_crates_in_root: RwLock<FxHashMap<SmolStr, CratePersistentId>>,

    /// A file included via `include!` macro has the same [`FileInfo::mod_data`] as the main
    /// file, but a different [`FileInfo::hash`] and [`FileInfo::modification_stamp`].
    pub file_infos: RwLock<FxHashMap<FileId, FileInfo>>,

    /// Files which currently do not exist, but could affect resolve if created:
    /// - for unresolved mod declarations - `.../name.rs` and `.../name/mod.rs`
    /// - for unresolved `include!` macro - the corresponding file
    ///
    /// Should be empty if compilation is successful.
    pub missed_files: RwLock<Vec<VfsPath>>,

    /// External files (and directories) procedural macro expansions depend on, see
    /// `ExpansionDependencies`. The def map is rebuilt when they change.
    pub tracked_files: RwLock<FxHashSet<VfsPath>>,

    pub timestamp: i64,

    /// Stored as a memory optimization.
    pub root_as_per_ns: PerNs,

    pub glob_import_graph: RwLock<GlobImportGraph>,

    /// The two maps share the expansion names.
    pub expansion_name_to_macro_call: RwLock<FxHashMap<Arc<str>, MacroCallLightInfo>>,
    pub macro_call_to_expansion_name: RwLock<FxHashMap<MacroIndex, Arc<str>>>,
    /// The items whose attribute procedural macro failed to expand. Like rust-analyzer, we keep
    /// them unexpanded, as if their attribute macros were identity ones, so that one failing
    /// macro doesn't make the item and its uses unresolved.
    pub failed_attr_macro_calls: RwLock<FxHashSet<MacroIndex>>,

    /// The modules containing cfg-enabled impls (directly, in macro expansions or nested in
    /// blocks of their items), by the fingerprints of the impl self types, see
    /// `TyFingerprint`. The modules are in the order of collection, without duplicates; most
    /// fingerprints have impls in one or two modules only.
    pub impls: RwLock<FxHashMap<SmolStr, ImplMods>>,

    /// The expanded attribute and derive macro calls of the items of files (outside macro
    /// expansions), by the macro index of the item, so that a change of their bodies alone
    /// can update the expansions without rebuilding the def map.
    pub(crate) proc_macro_calls: RwLock<FxHashMap<MacroIndex, ProcMacroCallRecord>>,

    /// Changes whenever the expansion names change: when the def map is built and when the
    /// expansions of [`CrateDefMap::proc_macro_calls`] are updated.
    expansions_stamp: AtomicI64,
}

/// The modules containing impls for one type fingerprint, see [`CrateDefMap::impls`].
pub type ImplMods = SmallVec<[Arc<ModData>; 2]>;

impl CrateDefMap {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        crate_: CratePersistentId,
        root: Arc<ModData>,
        direct_dependencies_def_maps: FxHashMap<SmolStr, Arc<CrateDefMap>>,
        all_dependencies_def_maps: FxHashMap<CratePersistentId, Arc<CrateDefMap>>,
        initial_extern_prelude: FxHashMap<SmolStr, Arc<CrateDefMap>>,
        meta_data: CrateMetaData,
        root_mod_macro_index: i32,
        stdlib_attributes: Attributes,
        recursion_limit_raw: i32,
        crate_description: String,
    ) -> CrateDefMap {
        let extern_prelude = initial_extern_prelude
            .into_iter()
            .map(|(name, def_map)| (name, def_map.crate_))
            .collect();
        let timestamp = next_timestamp();
        let root_as_per_ns = PerNs::types(VisItem::new(
            root.path.clone(),
            Visibility::Public,
            true,
            false,
            true,
        ));
        CrateDefMap {
            crate_,
            root,
            direct_dependencies_def_maps,
            all_dependencies_def_maps,
            meta_data,
            root_mod_macro_index,
            stdlib_attributes,
            recursion_limit_raw,
            crate_description,
            prelude: RwLock::new(None),
            extern_prelude: RwLock::new(extern_prelude),
            extern_crates_in_root: RwLock::new(FxHashMap::default()),
            file_infos: RwLock::new(FxHashMap::default()),
            missed_files: RwLock::new(Vec::new()),
            tracked_files: RwLock::new(FxHashSet::default()),
            timestamp,
            root_as_per_ns,
            glob_import_graph: RwLock::new(GlobImportGraph::new()),
            expansion_name_to_macro_call: RwLock::new(FxHashMap::default()),
            macro_call_to_expansion_name: RwLock::new(FxHashMap::default()),
            failed_attr_macro_calls: RwLock::new(FxHashSet::default()),
            impls: RwLock::new(FxHashMap::default()),
            proc_macro_calls: RwLock::new(FxHashMap::default()),
            expansions_stamp: AtomicI64::new(timestamp),
        }
    }

    /// See [`CrateDefMap::expansions_stamp`].
    pub fn expansions_stamp(&self) -> i64 {
        self.expansions_stamp.load(Ordering::Acquire)
    }

    pub(crate) fn bump_expansions_stamp(&self) {
        self.expansions_stamp
            .store(next_timestamp(), Ordering::Release);
    }

    pub fn is_at_least_edition2018(&self) -> bool {
        self.meta_data.edition >= Edition::Edition2018
    }

    pub fn recursion_limit(&self) -> i32 {
        self.recursion_limit_raw.min(get_maximum_recursion_limit())
    }

    pub fn get_def_map(&self, crate_: CratePersistentId) -> Option<&CrateDefMap> {
        if crate_ == self.crate_ {
            Some(self)
        } else {
            self.all_dependencies_def_maps.get(&crate_).map(|it| &**it)
        }
    }

    /// The def maps of all dependencies of the crate, by crate id.
    pub fn all_dependencies_def_maps(&self) -> &FxHashMap<CratePersistentId, Arc<CrateDefMap>> {
        &self.all_dependencies_def_maps
    }

    pub fn get_mod_data(
        &self,
        path: &ModPath,
        hanging_mod_data: Option<&Arc<ModData>>,
    ) -> Option<Arc<ModData>> {
        match hanging_mod_data {
            None => {
                let Some(def_map) = self.get_def_map(path.crate_) else {
                    tracing::error!(target: RESOLVE_LOG, "Can't find ModData for path {path}");
                    return None;
                };
                def_map.root.get_child_mod_data(&path.segments)
            }
            Some(hanging_mod_data) => find_hanging_mod_data(path, hanging_mod_data)
                .or_else(|| self.get_mod_data(path, hanging_mod_data.context.as_ref())),
        }
    }

    pub fn try_cast_to_mod_data(
        &self,
        types: &VisItem,
        hanging_mod_data: Option<&Arc<ModData>>,
    ) -> Option<Arc<ModData>> {
        if !types.is_mod_or_enum {
            return None;
        }
        self.get_mod_data(&types.path, hanging_mod_data)
    }

    pub fn get_mod_data_rs_mod(&self, db: &RoverDb, mod_: &AnyRsMod) -> Option<Arc<ModData>> {
        if let AnyRsMod::File(file) = mod_ {
            let original_file = RsFile::new(file.clone()).original_file(db);
            let file_id = original_file.as_file()?.file_id()?;
            return self
                .file_infos
                .read()
                .get(&file_id)
                .map(|file_info| file_info.mod_data.clone());
        }
        let parent_mod = mod_.super_(db)?;
        let parent_mod_data = self.get_mod_data_rs_mod(db, &parent_mod)?;
        let name = mod_.mod_name(db)?;
        parent_mod_data.child_modules.read().get(&name).cloned()
    }

    pub fn get_macro_info(&self, macro_def: &VisItem) -> Option<MacroDefInfo> {
        let def_map = self.get_def_map(macro_def.crate_())?;
        def_map.do_get_macro_info(macro_def)
    }

    fn do_get_macro_info(&self, macro_def: &VisItem) -> Option<MacroDefInfo> {
        let containing_mod = self.get_mod_data(&macro_def.containing_mod(), None)?;
        let name = macro_def.name();
        let proc_macro_kind = containing_mod.proc_macros.read().get(name).copied();
        if let Some(proc_macro_kind) = proc_macro_kind {
            let kind = get_hardcode_proc_macro_properties(&self.meta_data.name, name);
            return Some(MacroDefInfo::Proc(Arc::new(ProcMacroDefInfo {
                crate_: containing_mod.crate_,
                path: macro_def.path.clone(),
                proc_macro_kind,
                proc_macro_artifact: self.meta_data.proc_macro_artifact.clone(),
                kind,
            })));
        }
        if let Some(macro2) = containing_mod.macros2.read().get(name) {
            return Some(MacroDefInfo::Decl2(macro2.clone()));
        }
        let legacy_macros = containing_mod.legacy_macros.read();
        let Some(macro_infos) = legacy_macros.get(name) else {
            tracing::error!(target: RESOLVE_LOG, "Can't find definition for macro {macro_def}");
            return None;
        };
        let decl_macros: Vec<Arc<DeclMacroDefInfo>> = macro_infos
            .iter()
            .filter_map(|info| match info {
                MacroDefInfo::Decl(def) => Some(def.clone()),
                MacroDefInfo::Decl2(_) | MacroDefInfo::Proc(_) => None,
            })
            .collect();
        if decl_macros.is_empty() {
            tracing::error!(target: RESOLVE_LOG, "Can't find declarative definition for macro {macro_def}");
            return None;
        }
        Some(MacroDefInfo::Decl(decl_macros.single_public_or_first()))
    }

    /// Imports all exported macros from another crate.
    ///
    /// Exported macros are just all macros in the root module scope. Note that it contains not
    /// only all `#[macro_export]` macros, but also all aliases created by `use` in the root
    /// module, ignoring the visibility of `use`.
    pub fn add_impl(&self, fingerprint: &SmolStr, containing_mod: &Arc<ModData>) {
        let mut impls = self.impls.write();
        let mods = impls.entry(fingerprint.clone()).or_default();
        if !mods.iter().any(|it| Arc::ptr_eq(it, containing_mod)) {
            mods.push(containing_mod.clone());
        }
    }

    /// The modules containing cfg-enabled impls for types with the fingerprint.
    pub fn mods_with_impls(&self, fingerprint: &str) -> ImplMods {
        self.impls
            .read()
            .get(fingerprint)
            .cloned()
            .unwrap_or_default()
    }

    /// Releases the spare capacity of all tables of the def map and of its modules. Called
    /// once the def map is built: its tables then grow only on incremental updates, while the
    /// def maps of all crates of a large workspace stay in memory.
    pub fn compact(&self) {
        self.root
            .visit_descendants(&mut |mod_data| mod_data.compact());
        self.extern_prelude.write().shrink_to_fit();
        self.extern_crates_in_root.write().shrink_to_fit();
        self.file_infos.write().shrink_to_fit();
        self.missed_files.write().shrink_to_fit();
        self.expansion_name_to_macro_call.write().shrink_to_fit();
        self.macro_call_to_expansion_name.write().shrink_to_fit();
        self.proc_macro_calls.write().shrink_to_fit();
        self.failed_attr_macro_calls.write().shrink_to_fit();
        let mut impls = self.impls.write();
        for mods in impls.values_mut() {
            mods.shrink_to_fit();
        }
        impls.shrink_to_fit();
    }

    pub fn import_all_macros_exported(&self, from: &CrateDefMap) {
        let exported: Vec<(SmolStr, PerNs)> = from
            .root
            .visible_items
            .read()
            .entries()
            .map(|(name, def)| (name.clone(), def))
            .collect();
        for (name, def) in exported {
            // `macro_use` only brings things into legacy scope.
            for macro_def in &def.macros {
                let Some(macro_info) = from.get_macro_info(macro_def) else {
                    continue;
                };
                self.root.add_legacy_macro(name.clone(), macro_info);
            }
        }
    }

    pub fn add_visited_file(
        &self,
        db: &RoverDb,
        file: &RsFile,
        mod_data: &Arc<ModData>,
        file_hash: HashCode,
        structure_hash: HashCode,
        include_macro_index: Option<MacroIndex>,
    ) {
        let Some(file_id) = file.file_id() else {
            tracing::error!(target: RESOLVE_LOG, "Visited file without a file id in {self}");
            return;
        };
        let mut file_infos = self.file_infos.write();
        let mut all_include_macro_indices = Vec::new();
        if let Some(existing) = file_infos.get_mut(&file_id) {
            if let Some(index) = &include_macro_index
                && existing.include_macro_index.is_some()
            {
                if !existing.all_include_macro_indices.contains(index) {
                    existing.all_include_macro_indices.push(index.clone());
                }
                // The first enabled `include!` of a file is the one the file is resolved in
                let keep_existing = existing.mod_data.is_deeply_enabled_by_cfg()
                    || !mod_data.is_deeply_enabled_by_cfg();
                if keep_existing {
                    return;
                }
                all_include_macro_indices = std::mem::take(&mut existing.all_include_macro_indices);
            } else if !mod_data.is_deeply_enabled_by_cfg()
                && existing.mod_data.is_deeply_enabled_by_cfg()
            {
                return;
            }
        }
        if all_include_macro_indices.is_empty() {
            all_include_macro_indices.extend(include_macro_index.clone());
        }
        file_infos.insert(
            file_id,
            FileInfo {
                modification_stamp: file.modification_stamp_for_resolve(db),
                mod_data: mod_data.clone(),
                hash: file_hash,
                structure_hash,
                include_macro_index,
                all_include_macro_indices,
            },
        );
    }
}

impl fmt::Display for CrateDefMap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.crate_description)
    }
}

impl fmt::Debug for CrateDefMap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "CrateDefMap({})", self.crate_description)
    }
}

#[derive(Debug, Clone)]
pub struct FileInfo {
    /// The modification stamp of the file's content (see `modification_stamp_for_resolve`).
    pub modification_stamp: u64,
    /// Optimization for [`CrateDefMap::get_mod_data_rs_mod`].
    pub mod_data: Arc<ModData>,
    pub hash: HashCode,
    /// See `HashCalculator::get_file_structure_hash`.
    pub structure_hash: HashCode,
    /// Non-`None` if the file is included via `include!` macro. If the file is included in
    /// several places, this is the first cfg-enabled one, which the file is resolved in.
    pub include_macro_index: Option<MacroIndex>,
    /// All `include!` macro calls including the file, in the order of collection.
    pub all_include_macro_indices: Vec<MacroIndex>,
}

/// We give macro index to each macro def, macro call, and mod.
///
/// Consider macro call `foo1` inside `mod1::mod2`. Then `foo1` will have macro index
/// `[crateIndex, index1, index2, localIndex1]`, where
/// - `crateIndex` - unique index of crate, greater than all indexes of all crate dependencies
/// - `index1` - local index of `mod1` (in crate root)
/// - `index2` - local index of `mod2` (in `mod1`)
/// - `localIndex1` - local index of macro call (in `mod2`)
///
/// Consider `foo1` macro call expands to `foo2` macro call, which expands to `foo3` macro call.
/// Then `foo2` will have macro index
/// `[crateIndex, index1, index2, localIndex1, localIndex2, localIndex3]`, where
/// - `localIndex2` - local index of `foo2` inside elements expanded from `foo1`
///
/// MacroIndex is used:
/// - when resolving macro call, to choose macro def lexically before macro call
/// - when propagating macros from mod with `macro_use` attribute, to determine modules to
///   which propagate
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct MacroIndex {
    pub indices: Arc<[i32]>,
}

impl MacroIndex {
    pub fn new(indices: impl Into<Arc<[i32]>>) -> MacroIndex {
        MacroIndex {
            indices: indices.into(),
        }
    }

    pub fn parent(&self) -> MacroIndex {
        MacroIndex::new(&self.indices[..self.indices.len() - 1])
    }

    pub fn last(&self) -> i32 {
        *self
            .indices
            .last()
            .expect("invariant: a macro index is never empty")
    }

    pub fn append(&self, index: i32) -> MacroIndex {
        let mut indices = self.indices.to_vec();
        indices.push(index);
        MacroIndex::new(indices)
    }

    /// Equivalent to `call < mod && !is_prefix(call, mod)`.
    pub fn should_propagate(call: &MacroIndex, mod_: &MacroIndex) -> bool {
        let call_indices = &call.indices;
        let mod_indices = &mod_.indices;
        let common_prefix = call_indices
            .iter()
            .zip(mod_indices.iter())
            .take_while(|(a, b)| a == b)
            .count();
        common_prefix != call_indices.len()
            && common_prefix != mod_indices.len()
            && call_indices[common_prefix] < mod_indices[common_prefix]
    }
}

impl fmt::Display for MacroIndex {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}", &*self.indices)
    }
}

/// A module (or an enum, or a hanging local scope) of a crate as seen by name resolution.
///
/// Always lives in an `Arc`; equality and hashing are by identity.
pub struct ModData {
    this: Weak<ModData>,
    parent: Option<Weak<ModData>>,
    pub crate_: CratePersistentId,
    pub path: ModPath,
    pub macro_index: MacroIndex,
    /// For `RsModItem`:
    /// - [`ModData::is_enabled_by_cfg_inner`] is always true
    /// - [`ModData::is_deeply_enabled_by_cfg_outer`] equals [`ModData::is_deeply_enabled_by_cfg`]
    ///
    /// For `RsFile`:
    /// - [`ModData::is_enabled_by_cfg_inner`] corresponds to file level cfg attributes
    ///   (`#![cfg(...)]`)
    /// - [`ModData::is_deeply_enabled_by_cfg_outer`] corresponds to
    ///   `parent.is_deeply_enabled_by_cfg` plus cfg attributes on the mod declaration
    pub is_deeply_enabled_by_cfg_outer: bool,
    pub is_enabled_by_cfg_inner: bool,
    /// The module (or one of its ancestors) exists only when `cfg(test)` is enabled. Computed
    /// only for crates of non-workspace packages, whose test code is never compiled as a part
    /// of the workspace, so macro calls in it are not expanded; always `false` in workspace
    /// crates. See `CollectorContext::non_test_cfg_evaluator`.
    pub is_cfg_test_only: bool,
    /// Id of the containing file.
    pub file_id: Option<FileId>,
    /// Starts with `::`.
    pub file_relative_path: String,
    /// `file_id` of the owning directory.
    pub owned_directory_id: Option<FileId>,
    pub has_path_attribute: bool,
    pub has_macro_use: bool,
    pub is_enum: bool,
    /// A normal cargo crate with a physical crate root, etc.
    pub is_normal_crate: bool,
    /// `Some` when `self` corresponds to `RsBlock`, `RsCodeFragment`, etc. See
    /// `get_hanging_mod_info`.
    pub context: Option<Arc<ModData>>,
    /// The scope is `RsBlock`.
    pub is_block: bool,
    /// Only for debug.
    pub crate_description: String,

    root_mod_data: Weak<ModData>,

    /// Basically `FxHashMap<SmolStr, PerNs>`.
    pub visible_items: RwLock<PerNsHashMap<SmolStr>>,

    pub child_modules: RwLock<FxHashMap<SmolStr, Arc<ModData>>>,

    /// Macros visible in the current module in legacy textual scope. Module scoped macros are
    /// inserted into [`ModData::visible_items`] instead. Currently stores only cfg-enabled
    /// macros.
    pub legacy_macros: RwLock<SmartListMap<SmolStr, MacroDefInfo>>,

    /// Explicitly declared macros 2.0 (`pub macro $name ...`).
    pub macros2: RwLock<FxHashMap<SmolStr, Arc<DeclMacro2DefInfo>>>,

    /// Explicitly declared proc macros.
    pub proc_macros: RwLock<FxHashMap<SmolStr, RsProcMacroKind>>,

    /// Traits imported via `use Trait as _;`.
    pub unnamed_trait_imports: RwLock<FxHashMap<ModPath, Visibility>>,

    /// Makes sense only for files ([`ModData::is_rs_file`]). `false` means that `self` is not
    /// accessible from [`CrateDefMap::root`] through [`ModData::child_modules`], but can be
    /// accessible using [`CrateDefMap::file_infos`]. It could happen when two mod declarations
    /// with the same path have different cfg-attributes.
    is_shadowed_by_other_file: AtomicBool,

    as_vis_item: OnceLock<VisItem>,

    directory_contained_all_child_files: RwLock<Option<FileId>>,

    pub timestamp: i64,
}

impl ModData {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        parent: Option<&Arc<ModData>>,
        crate_: CratePersistentId,
        path: ModPath,
        macro_index: MacroIndex,
        is_deeply_enabled_by_cfg_outer: bool,
        is_enabled_by_cfg_inner: bool,
        is_cfg_test_only: bool,
        file_id: Option<FileId>,
        file_relative_path: String,
        owned_directory_id: Option<FileId>,
        has_path_attribute: bool,
        has_macro_use: bool,
        is_enum: bool,
        is_normal_crate: bool,
        context: Option<Arc<ModData>>,
        is_block: bool,
        crate_description: String,
    ) -> Arc<ModData> {
        let directory_contained_all_child_files = if is_normal_crate {
            owned_directory_id.or_else(|| {
                parent
                    .expect("invariant: a module of a normal crate without owned directory has a parent")
                    .directory_contained_all_child_files()
            })
        } else {
            None
        };
        Arc::new_cyclic(|this| {
            let root_mod_data = match parent {
                Some(parent) => parent.root_mod_data.clone(),
                None => this.clone(),
            };
            ModData {
                this: this.clone(),
                parent: parent.map(Arc::downgrade),
                crate_,
                path,
                macro_index,
                is_deeply_enabled_by_cfg_outer,
                is_enabled_by_cfg_inner,
                is_cfg_test_only,
                file_id,
                file_relative_path,
                owned_directory_id,
                has_path_attribute,
                has_macro_use,
                is_enum,
                is_normal_crate,
                context,
                is_block,
                crate_description,
                visible_items: RwLock::new(PerNsHashMap::new(this.clone(), root_mod_data.clone())),
                root_mod_data,
                child_modules: RwLock::new(FxHashMap::default()),
                legacy_macros: RwLock::new(SmartListMap::new()),
                macros2: RwLock::new(FxHashMap::default()),
                proc_macros: RwLock::new(FxHashMap::default()),
                unnamed_trait_imports: RwLock::new(FxHashMap::default()),
                is_shadowed_by_other_file: AtomicBool::new(true),
                as_vis_item: OnceLock::new(),
                directory_contained_all_child_files: RwLock::new(
                    directory_contained_all_child_files,
                ),
                timestamp: next_timestamp(),
            }
        })
    }

    /// The `Arc` holding `self`.
    pub fn arc(&self) -> Arc<ModData> {
        self.this
            .upgrade()
            .expect("invariant: a ModData is only accessed through its Arc")
    }

    pub fn parent(&self) -> Option<Arc<ModData>> {
        self.parent.as_ref().and_then(Weak::upgrade)
    }

    /// `true` if the module is a separate `.rs` file (not an inline module).
    pub fn is_rs_file(&self) -> bool {
        self.file_relative_path.is_empty()
    }

    pub fn is_crate_root(&self) -> bool {
        self.parent.is_none()
    }

    pub fn name(&self) -> &SmolStr {
        self.path.name()
    }

    pub fn is_deeply_enabled_by_cfg(&self) -> bool {
        self.is_deeply_enabled_by_cfg_outer && self.is_enabled_by_cfg_inner
    }

    /// `self` and all its ancestors, starting from `self`.
    pub fn parents(&self) -> impl Iterator<Item = Arc<ModData>> + use<> {
        std::iter::successors(Some(self.arc()), |it| it.parent())
    }

    pub fn is_hanging(&self) -> bool {
        self.context.is_some()
    }

    pub fn root_mod_data(&self) -> Arc<ModData> {
        self.root_mod_data
            .upgrade()
            .expect("invariant: the root ModData outlives its descendants")
    }

    pub fn visibility_in_self(&self) -> Visibility {
        Visibility::Restricted(self.this.clone())
    }

    pub fn is_shadowed_by_other_file(&self) -> bool {
        self.is_shadowed_by_other_file.load(Ordering::Acquire)
    }

    pub fn set_is_shadowed_by_other_file(&self, value: bool) {
        self.is_shadowed_by_other_file
            .store(value, Ordering::Release);
    }

    pub fn directory_contained_all_child_files(&self) -> Option<FileId> {
        *self.directory_contained_all_child_files.read()
    }

    pub fn set_directory_contained_all_child_files(&self, value: Option<FileId>) {
        *self.directory_contained_all_child_files.write() = value;
    }

    /// Means that the mod declaration has a path attribute or any parent inline mod (that is a
    /// mod which is inside the file containing the mod decl) has a path attribute.
    pub fn has_path_attribute_relative_to_parent_file(&self) -> bool {
        match self.parent() {
            None => false,
            Some(parent) if parent.is_rs_file() => self.has_path_attribute,
            Some(parent) => {
                parent.has_path_attribute_relative_to_parent_file() || self.has_path_attribute
            }
        }
    }

    pub fn get_visible_item(&self, name: &str) -> PerNs {
        self.visible_items.read().get(name).unwrap_or(PerNs::EMPTY)
    }

    pub fn get_visible_items(
        &self,
        filter_visibility: impl Fn(&Visibility) -> bool,
    ) -> Vec<(SmolStr, PerNs)> {
        let mut items: Vec<(SmolStr, PerNs)> = self
            .visible_items
            .read()
            .entries()
            .map(|(name, def)| (name.clone(), def.filter_visibility(&filter_visibility)))
            .filter(|(_, def)| !def.is_empty())
            .collect();
        let unnamed_trait_imports = self.unnamed_trait_imports.read();
        items.extend(
            unnamed_trait_imports
                .iter()
                .filter(|(_, visibility)| filter_visibility(visibility))
                .map(|(path, visibility)| {
                    let trait_ = VisItem::new(path.clone(), visibility.clone(), false, true, true);
                    (SmolStr::new_static("_"), PerNs::types(trait_))
                }),
        );
        items
    }

    /// Returns `true` if [`ModData::visible_items`] were changed.
    pub fn add_visible_item(&self, name: &str, def: PerNs) -> bool {
        push_resolution_from_import(self, name, def)
    }

    pub fn as_vis_item(&self) -> VisItem {
        debug_assert!(
            !self.is_crate_root(),
            "Use CrateDefMap::root_as_per_ns for root ModData"
        );
        self.as_vis_item
            .get()
            .expect("invariant: as_vis_item is set right after the child ModData is collected")
            .clone()
    }

    pub fn set_as_vis_item(&self, vis_item: VisItem) {
        let _ = self.as_vis_item.set(vis_item);
    }

    pub fn as_per_ns(&self) -> PerNs {
        match &self.context {
            Some(context) => context.as_per_ns(),
            None => PerNs::types(self.as_vis_item()),
        }
    }

    pub fn get_child_mod_data(&self, relative_path: &[SmolStr]) -> Option<Arc<ModData>> {
        relative_path
            .iter()
            .try_fold(self.arc(), |mod_data, segment| {
                mod_data.child_modules.read().get(segment).cloned()
            })
    }

    pub fn get_nth_parent(&self, n: usize) -> Option<Arc<ModData>> {
        let mut current = self.arc();
        for _ in 0..n {
            current = current.parent()?;
        }
        Some(current)
    }

    pub fn add_legacy_macro(&self, name: SmolStr, def_info: MacroDefInfo) {
        self.legacy_macros.write().add_value(name, def_info);
    }

    pub fn add_legacy_macros(&self, defs: &LegacyMacros) {
        for (name, def) in defs {
            self.add_legacy_macro(name.clone(), MacroDefInfo::Decl(def.clone()));
        }
    }

    /// Releases the spare capacity of the tables of the module, see [`CrateDefMap::compact`].
    pub fn compact(&self) {
        self.visible_items.write().compact();
        self.legacy_macros.write().compact();
        self.child_modules.write().shrink_to_fit();
        self.macros2.write().shrink_to_fit();
        self.proc_macros.write().shrink_to_fit();
        self.unnamed_trait_imports.write().shrink_to_fit();
    }

    pub fn visit_descendants(&self, visitor: &mut dyn FnMut(&Arc<ModData>)) {
        let this = self.arc();
        visitor(&this);
        let children: Vec<Arc<ModData>> = self.child_modules.read().values().cloned().collect();
        for child in children {
            child.visit_descendants(visitor);
        }
    }
}

impl PartialEq for ModData {
    fn eq(&self, other: &ModData) -> bool {
        std::ptr::eq(self, other)
    }
}

impl Eq for ModData {}

impl Hash for ModData {
    fn hash<H: Hasher>(&self, state: &mut H) {
        std::ptr::hash(self, state);
    }
}

impl fmt::Display for ModData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "ModData({}, crate={})",
            self.path, self.crate_description
        )
    }
}

impl fmt::Debug for ModData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct PerNs {
    pub types: Vec<VisItem>,
    pub values: Vec<VisItem>,
    pub macros: Vec<VisItem>,
}

impl PerNs {
    pub const EMPTY: PerNs = PerNs {
        types: Vec::new(),
        values: Vec::new(),
        macros: Vec::new(),
    };

    pub fn new(types: Vec<VisItem>, values: Vec<VisItem>, macros: Vec<VisItem>) -> PerNs {
        PerNs {
            types,
            values,
            macros,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.types.is_empty() && self.values.is_empty() && self.macros.is_empty()
    }

    pub fn has_all_namespaces(&self) -> bool {
        !self.types.is_empty() && !self.values.is_empty() && !self.macros.is_empty()
    }

    pub fn adjust(&self, visibility: &Visibility, is_from_named_import: bool) -> PerNs {
        self.map_items(|it| it.adjust(visibility, is_from_named_import))
    }

    pub fn filter_visibility(&self, filter: impl Fn(&Visibility) -> bool) -> PerNs {
        let filter_items = |items: &[VisItem]| {
            items
                .iter()
                .filter(|it| filter(&it.visibility))
                .cloned()
                .collect()
        };
        PerNs::new(
            filter_items(&self.types),
            filter_items(&self.values),
            filter_items(&self.macros),
        )
    }

    pub fn or(&self, other: &PerNs) -> PerNs {
        if self.is_empty() {
            return other.clone();
        }
        if other.is_empty() {
            return self.clone();
        }
        PerNs::new(
            PerNs::or_vis_items(&self.types, &other.types),
            PerNs::or_vis_items(&self.values, &other.values),
            PerNs::or_vis_items(&self.macros, &other.macros),
        )
    }

    fn or_vis_items(this: &[VisItem], other: &[VisItem]) -> Vec<VisItem> {
        if this.is_empty() || other.is_empty() {
            return if this.is_empty() { other } else { this }.to_vec();
        }
        if other.visibility_type().is_wider(this.visibility_type()) {
            other.to_vec()
        } else {
            this.to_vec()
        }
    }

    pub fn map_items(&self, f: impl Fn(&VisItem) -> VisItem) -> PerNs {
        PerNs::new(
            self.types.iter().map(&f).collect(),
            self.values.iter().map(&f).collect(),
            self.macros.iter().map(&f).collect(),
        )
    }

    /// - Keeps only items with the greatest visibility (e.g. [`Visibility::Invisible`] and
    ///   [`Visibility::Public`] -> keep only [`Visibility::Public`]).
    /// - If all items have [`Visibility::CfgDisabled`] visibility, keeps only one item for
    ///   performance reasons.
    pub fn adjust_multiresolve(&self) -> PerNs {
        if self.types.len() <= 1 && self.values.len() <= 1 && self.macros.len() <= 1 {
            return self.clone();
        }
        fn adjust(items: &[VisItem]) -> Vec<VisItem> {
            let visibility_type = match items.iter().map(|it| it.visibility.type_()).max() {
                Some(visibility_type) if items.len() > 1 => visibility_type,
                _ => return items.to_vec(),
            };
            if visibility_type == VisibilityType::CfgDisabled {
                return vec![items[0].clone()];
            }
            items
                .iter()
                .filter(|it| it.visibility.type_() == visibility_type)
                .cloned()
                .collect()
        }
        PerNs::new(
            adjust(&self.types),
            adjust(&self.values),
            adjust(&self.macros),
        )
    }

    pub fn get_vis_items(&self, namespace: Namespace) -> &[VisItem] {
        match namespace {
            Namespace::Types => &self.types,
            Namespace::Values => &self.values,
            Namespace::Macros => &self.macros,
            Namespace::Lifetimes => &[],
        }
    }

    pub fn get_vis_items_by_namespace(&self) -> [(&[VisItem], Namespace); 3] {
        [
            (&self.types, Namespace::Types),
            (&self.values, Namespace::Values),
            (&self.macros, Namespace::Macros),
        ]
    }

    pub fn from(vis_item: VisItem, ns: Namespaces) -> PerNs {
        let in_ns = |namespace| {
            if ns.contains_ns(namespace) {
                vec![vis_item.clone()]
            } else {
                Vec::new()
            }
        };
        PerNs::new(
            in_ns(Namespace::Types),
            in_ns(Namespace::Values),
            in_ns(Namespace::Macros),
        )
    }

    pub fn types(vis_item: VisItem) -> PerNs {
        PerNs::new(vec![vis_item], Vec::new(), Vec::new())
    }

    pub fn macros(vis_item: VisItem) -> PerNs {
        PerNs::new(Vec::new(), Vec::new(), vec![vis_item])
    }
}

/// The item which can be visible in the module (either directly declared or imported).
/// Could be an `RsEnumVariant` (because it can be imported).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct VisItem {
    /// Full path to the item, including its name. Note: can't store the containing mod and the
    /// name separately, because a [`VisItem`] could be used for a crate root.
    pub path: ModPath,
    pub visibility: Visibility,
    pub is_mod_or_enum: bool,
    pub is_trait: bool,
    /// Records whether this item was added to the mod scope with a named or a glob import.
    /// Needed to determine whether we can override it (usual imports override glob-imports).
    /// Used only in `DefCollector`, but stored here as an optimization.
    pub is_from_named_import: bool,
}

impl VisItem {
    pub const EMPTY_ARRAY: &'static [VisItem] = &[];

    pub fn new(
        path: ModPath,
        visibility: Visibility,
        is_mod_or_enum: bool,
        is_trait: bool,
        is_from_named_import: bool,
    ) -> VisItem {
        debug_assert!(is_mod_or_enum || !path.segments.is_empty());
        VisItem {
            path,
            visibility,
            is_mod_or_enum,
            is_trait,
            is_from_named_import,
        }
    }

    /// Mod where the item is explicitly declared.
    pub fn containing_mod(&self) -> ModPath {
        self.path.parent()
    }

    pub fn name(&self) -> &SmolStr {
        self.path.name()
    }

    pub fn crate_(&self) -> CratePersistentId {
        self.path.crate_
    }

    pub fn is_crate_root(&self) -> bool {
        self.path.segments.is_empty()
    }

    pub fn adjust(&self, visibility_new: &Visibility, is_from_named_import: bool) -> VisItem {
        VisItem {
            visibility: visibility_new.intersect(&self.visibility),
            is_from_named_import,
            ..self.clone()
        }
    }
}

impl fmt::Display for VisItem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.visibility, self.path)
    }
}

#[derive(Clone)]
pub enum Visibility {
    Public,

    /// Includes private visibility. Must be created with [`ModData::visibility_in_self`];
    /// equality is the identity of the module.
    Restricted(Weak<ModData>),

    /// Means that we have an import to a private item. So normally we should ignore such a
    /// [`VisItem`] (it is not accessible), but we record it for completion, etc.
    Invisible,

    CfgDisabled,
}

impl Visibility {
    /// The module of a [`Visibility::Restricted`] visibility.
    pub fn in_mod(&self) -> Option<Arc<ModData>> {
        match self {
            Visibility::Restricted(in_mod) => in_mod.upgrade(),
            _ => None,
        }
    }

    pub fn is_visible_from_other_crate(&self) -> bool {
        matches!(self, Visibility::Public)
    }

    pub fn is_visible_from_mod(&self, mod_: &ModData) -> bool {
        match self {
            Visibility::Public => true,
            Visibility::Restricted(in_mod) => in_mod
                .upgrade()
                .is_some_and(|in_mod| in_mod.path.is_sub_path_of(&mod_.path)),
            Visibility::Invisible | Visibility::CfgDisabled => false,
        }
    }

    pub fn is_strictly_more_permissive(&self, other: &Visibility) -> bool {
        match (self, other) {
            (Visibility::Restricted(in_mod), Visibility::Restricted(other_in_mod)) => {
                let (Some(in_mod), Some(other_in_mod)) = (in_mod.upgrade(), other_in_mod.upgrade())
                else {
                    return false;
                };
                in_mod.crate_ == other_in_mod.crate_
                    && !Arc::ptr_eq(&in_mod, &other_in_mod)
                    && other_in_mod.parents().any(|it| Arc::ptr_eq(&it, &in_mod))
            }
            (Visibility::Public, _) => !matches!(other, Visibility::Public),
            (Visibility::Restricted(_), _) => {
                matches!(other, Visibility::Invisible | Visibility::CfgDisabled)
            }
            (Visibility::Invisible, _) => matches!(other, Visibility::CfgDisabled),
            (Visibility::CfgDisabled, _) => false,
        }
    }

    pub fn intersect(&self, other: &Visibility) -> Visibility {
        if self.is_strictly_more_permissive(other) {
            other.clone()
        } else {
            self.clone()
        }
    }

    pub fn type_(&self) -> VisibilityType {
        match self {
            Visibility::Public | Visibility::Restricted(_) => VisibilityType::Normal,
            Visibility::Invisible => VisibilityType::Invisible,
            Visibility::CfgDisabled => VisibilityType::CfgDisabled,
        }
    }

    pub fn is_invisible(&self) -> bool {
        matches!(self, Visibility::Invisible | Visibility::CfgDisabled)
    }
}

impl PartialEq for Visibility {
    fn eq(&self, other: &Visibility) -> bool {
        match (self, other) {
            (Visibility::Public, Visibility::Public)
            | (Visibility::Invisible, Visibility::Invisible)
            | (Visibility::CfgDisabled, Visibility::CfgDisabled) => true,
            (Visibility::Restricted(a), Visibility::Restricted(b)) => Weak::ptr_eq(a, b),
            _ => false,
        }
    }
}

impl Eq for Visibility {}

impl Hash for Visibility {
    fn hash<H: Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        if let Visibility::Restricted(in_mod) = self {
            std::ptr::hash(in_mod.as_ptr(), state);
        }
    }
}

impl fmt::Display for Visibility {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Visibility::Public => f.write_str("Public"),
            Visibility::Restricted(in_mod) => match in_mod.upgrade() {
                Some(in_mod) => write!(f, "Restricted(in {})", in_mod.path),
                None => f.write_str("Restricted(<dropped>)"),
            },
            Visibility::Invisible => f.write_str("Invisible"),
            Visibility::CfgDisabled => f.write_str("CfgDisabled"),
        }
    }
}

impl fmt::Debug for Visibility {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum VisibilityType {
    CfgDisabled,
    Invisible,
    Normal,
}

impl VisibilityType {
    pub fn is_wider(self, other: VisibilityType) -> bool {
        self > other
    }
}

/// Path to a module or an item in a module.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ModPath {
    pub crate_: CratePersistentId,
    pub segments: ModPathSegments,
}

/// The segments of a [`ModPath`], shared by the clones of the path.
///
/// A thin pointer: a [`ModPath`] takes two words, which matters for the many paths stored in
/// the visible items of the modules of all crates.
#[derive(Clone)]
pub struct ModPathSegments(ThinArc<(), SmolStr>);

impl ModPathSegments {
    pub fn as_slice(&self) -> &[SmolStr] {
        &self.0.slice
    }
}

impl std::ops::Deref for ModPathSegments {
    type Target = [SmolStr];

    fn deref(&self) -> &[SmolStr] {
        self.as_slice()
    }
}

impl AsRef<[SmolStr]> for ModPathSegments {
    fn as_ref(&self) -> &[SmolStr] {
        self.as_slice()
    }
}

impl std::borrow::Borrow<[SmolStr]> for ModPathSegments {
    fn borrow(&self) -> &[SmolStr] {
        self.as_slice()
    }
}

impl PartialEq for ModPathSegments {
    fn eq(&self, other: &ModPathSegments) -> bool {
        self.0.ptr() == other.0.ptr() || self.as_slice() == other.as_slice()
    }
}

impl Eq for ModPathSegments {}

impl Hash for ModPathSegments {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.as_slice().hash(state);
    }
}

impl fmt::Debug for ModPathSegments {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.as_slice().fmt(f)
    }
}

impl From<Vec<SmolStr>> for ModPathSegments {
    fn from(segments: Vec<SmolStr>) -> ModPathSegments {
        ModPathSegments(ThinArc::from_header_and_iter((), segments.into_iter()))
    }
}

impl<const N: usize> From<[SmolStr; N]> for ModPathSegments {
    fn from(segments: [SmolStr; N]) -> ModPathSegments {
        ModPathSegments(ThinArc::from_header_and_iter((), segments.into_iter()))
    }
}

impl From<&[SmolStr]> for ModPathSegments {
    fn from(segments: &[SmolStr]) -> ModPathSegments {
        ModPathSegments(ThinArc::from_header_and_iter((), segments.iter().cloned()))
    }
}

impl ModPath {
    pub fn new(crate_: CratePersistentId, segments: impl Into<ModPathSegments>) -> ModPath {
        ModPath {
            crate_,
            segments: segments.into(),
        }
    }

    pub fn name(&self) -> &SmolStr {
        self.segments
            .last()
            .expect("invariant: the path of a named item is not empty")
    }

    pub fn parent(&self) -> ModPath {
        ModPath::new(self.crate_, &self.segments[..self.segments.len() - 1])
    }

    pub fn append(&self, segment: SmolStr) -> ModPath {
        let mut segments = self.segments.to_vec();
        segments.push(segment);
        ModPath::new(self.crate_, segments)
    }

    /// `mod1::mod2` is_sub_path_of `mod1::mod2::mod3`
    pub fn is_sub_path_of(&self, child: &ModPath) -> bool {
        self.crate_ == child.crate_ && child.segments.starts_with(&self.segments)
    }
}

impl fmt::Display for ModPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.segments.is_empty() {
            f.write_str("crate")
        } else {
            f.write_str(&self.segments.join("::"))
        }
    }
}
