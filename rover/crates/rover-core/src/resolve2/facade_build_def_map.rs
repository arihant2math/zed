//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve2/FacadeBuildDefMap.kt

use std::sync::{Arc, OnceLock};

use rover_cargo::project::workspace::{Edition, PackageOrigin, TargetKind};
use rover_cargo::util::rust_crate_util::AutoInjectedCrates;
use rover_db::RoverDb;
use rover_db::index::SourceRootKind;
use rustc_hash::FxHashMap;
use smol_str::SmolStr;

use crate::crate_::{CratePersistentId, CrateRef, Dependency};
use crate::psi::element::{AnyRsMod, RsFileNode, StubRef};
use crate::psi::ext::{
    AnyRsItemsOwner, LazyCfgEvaluator, RsDocAndAttributeOwnerExt, RsStubbedNode,
};
use crate::psi::rs_file::{Attributes, RsFile};
use crate::resolve::impl_lookup::DEFAULT_RECURSION_LIMIT;
use crate::resolve2::crate_def_map::{CrateDefMap, MacroIndex, ModData, ModPath};
use crate::resolve2::crate_modification_tracker::{CrateMetaData, is_crate_changed};
use crate::resolve2::def_collector::{DefCollector, Import, MacroCallInfoBase};
use crate::resolve2::mod_collector::{ModCollectorContext, collect_scope};
use crate::resolve2::path_resolution::ResolveMode;
use crate::utils::evaluation::{CfgEvaluator, ThreeValuedLogic};

/// Returns `None` if `crate_` has no `id` or `root_mod`, or if the crate should not be indexed
/// (e.g. a test/bench non-workspace crate).
pub fn build_def_map(
    db: &RoverDb,
    crate_: &CrateRef,
    all_dependencies_def_maps: &FxHashMap<CrateRef, Arc<CrateDefMap>>,
    pool: Option<&rayon::ThreadPool>,
    is_normal_crate: bool,
) -> Option<Arc<CrateDefMap>> {
    let mut context = CollectorContext::new(crate_.clone(), None);
    let def_map = Arc::new(build_def_map_containing_explicit_items(
        db,
        &mut context,
        all_dependencies_def_maps,
        is_normal_crate,
    )?);
    DefCollector::new(db, &def_map, context, pool).collect();
    debug_assert!(
        !is_normal_crate || !is_crate_changed(db, crate_, &def_map),
        "DefMap {def_map} should be up-to-date just after built"
    );
    Some(def_map)
}

/// Context for `ModCollector` and `DefCollector`.
#[derive(Debug)]
pub struct CollectorContext {
    pub crate_: CrateRef,
    /// See `get_hanging_mod_info`.
    pub hanging_mod_data: Option<Arc<ModData>>,

    /// All imports (including the ones expanded from macros - filled in `DefCollector`).
    pub imports: Vec<Import>,

    /// All macro calls.
    pub macro_calls: Vec<MacroCallInfoBase>,

    /// See [`CollectorContext::non_test_cfg_evaluator`].
    non_test_cfg_evaluator: OnceLock<Option<LazyCfgEvaluator>>,
}

impl CollectorContext {
    pub fn new(crate_: CrateRef, hanging_mod_data: Option<Arc<ModData>>) -> CollectorContext {
        CollectorContext {
            crate_,
            hanging_mod_data,
            imports: Vec::new(),
            macro_calls: Vec::new(),
            non_test_cfg_evaluator: OnceLock::new(),
        }
    }

    pub fn is_hanging_mode(&self) -> bool {
        self.hanging_mod_data.is_some()
    }

    /// The evaluator of `#[cfg]` attributes with `cfg(test)` disabled, `Some` only for crates
    /// of non-workspace packages.
    ///
    /// The test code of a dependency or of the standard library is never compiled as a part of
    /// the workspace, but `cfg(test)` is enabled for dependencies (see
    /// `CfgEvaluator::for_crate`) so that their test items are still resolvable. Macro calls
    /// in code disabled by this evaluator are not expanded, which saves the expansion of large
    /// test-only macros of registry crates on every workspace load.
    pub fn non_test_cfg_evaluator(&self) -> Option<&LazyCfgEvaluator> {
        self.non_test_cfg_evaluator
            .get_or_init(|| {
                let crate_ = &*self.crate_;
                (crate_.origin() != PackageOrigin::Workspace).then(|| {
                    LazyCfgEvaluator::NonLazy(
                        CfgEvaluator::for_crate_with_evaluate_unknown_cfg_to_false(
                            crate_,
                            crate_.evaluate_unknown_cfg_to_false(),
                            ThreeValuedLogic::False,
                        ),
                    )
                })
            })
            .as_ref()
    }
}

/// Whether `crate_` is a test or a bench target of a non-workspace package. Such targets are
/// never compiled as a part of the workspace, so macro calls in them are not expanded.
pub fn is_non_workspace_test_target(crate_: &CrateRef) -> bool {
    crate_.origin() != PackageOrigin::Workspace
        && matches!(crate_.kind(), TargetKind::Test | TargetKind::Bench)
}

fn build_def_map_containing_explicit_items(
    db: &RoverDb,
    context: &mut CollectorContext,
    all_dependencies_def_maps: &FxHashMap<CrateRef, Arc<CrateDefMap>>,
    is_normal_crate: bool,
) -> Option<CrateDefMap> {
    let crate_ = context.crate_.clone();
    let crate_id = crate_.id()?;
    let crate_root = crate_.root_mod(db)?;

    if is_normal_crate {
        let crate_root_file = crate_.root_mod_file()?;
        if !should_index_file(db, crate_root_file) {
            return None;
        }
    }

    let stdlib_attributes = file_stdlib_attributes(db, &crate_root, &crate_);
    let dependencies_info =
        get_dependencies_def_maps(&crate_, all_dependencies_def_maps, stdlib_attributes);

    let crate_description = format!("{crate_:?}");
    let root_mod_macro_index = all_dependencies_def_maps
        .values()
        .map(|it| it.root_mod_macro_index + 1)
        .max()
        .unwrap_or(0);
    let root_file_id = if is_normal_crate {
        crate_root.file_id()
    } else {
        None
    };
    let owned_directory_id = root_file_id.and_then(|file_id| {
        db.vfs()
            .file(file_id)?
            .parent()
            .map(|parent| parent.file_id())
    });
    let crate_root_data = ModData::new(
        None,
        crate_id,
        ModPath::new(crate_id, Vec::<SmolStr>::new()),
        MacroIndex::new(vec![root_mod_macro_index]),
        true,
        crate_root
            .psi_node()
            .is_enabled_by_cfg_self(db, Some(&crate_)),
        false,
        root_file_id,
        String::new(),
        owned_directory_id,
        false,
        false,
        false,
        is_normal_crate,
        None,
        false,
        crate_description.clone(),
    );
    let def_map = CrateDefMap::new(
        crate_id,
        crate_root_data,
        dependencies_info.direct_dependencies,
        dependencies_info.all_dependencies,
        dependencies_info.initial_extern_prelude,
        CrateMetaData::new(&crate_),
        root_mod_macro_index,
        stdlib_attributes,
        file_recursion_limit(db, &crate_root, &crate_),
        crate_description,
    );

    inject_prelude(&def_map);
    if let Some(import) = create_extern_crate_std_import(&def_map) {
        if let [name] = import.use_path.as_slice() {
            def_map.import_extern_crate_macros(name);
        }
        context.imports.push(import);
    }
    let mut mod_collector_context = ModCollectorContext::new(&def_map, context);
    let root = def_map.root.clone();
    let macro_index = root.macro_index.clone();
    collect_scope(
        db,
        &AnyRsItemsOwner::from(AnyRsMod::from(crate_root)),
        &root,
        &mut mod_collector_context,
        macro_index,
        None,
        None,
        false,
    );
    drop(mod_collector_context);

    Some(def_map)
}

/// Usually used to filter out test/bench non-workspace crates.
fn should_index_file(db: &RoverDb, file_id: rover_base::ids::FileId) -> bool {
    db.source_root(file_id) != SourceRootKind::MacroExpansion
}

fn file_stub_attributes<'a, T>(
    stub: Option<&'a StubRef>,
    get: impl FnOnce(&'a crate::stubs::stub_implementations::RsFileStub) -> T,
) -> Option<T> {
    let stub = stub?;
    let payload = stub.payload::<crate::stubs::stub_implementations::RsStubPayload>()?;
    RsFileNode::stub_of(payload).map(get)
}

/// The `#![no_std]`/`#![no_core]` attributes of the crate root `file` of `crate_`.
///
/// The `#[cfg(test)]` code of workspace crates is analyzed, so `cfg(test)` is on for these
/// attributes: `#![cfg_attr(not(test), no_std)]` does not apply there, as in a test build. This
/// needs `std`, which is missing from the sysroot of some embedded targets.
pub fn file_stdlib_attributes(db: &RoverDb, file: &RsFile, crate_: &CrateRef) -> Attributes {
    let stub = file.stub(db);
    if file_stub_attributes(stub.as_ref(), |it| it.may_have_stdlib_attributes()) == Some(false) {
        return Attributes::None;
    }
    let has_std_dependency = || {
        crate_.dependencies().iter().any(|dependency| {
            dependency.norm_name == AutoInjectedCrates::STD
                && dependency.crate_.origin() == PackageOrigin::Stdlib
        })
    };
    let attributes = if crate_.origin() == PackageOrigin::Workspace && has_std_dependency() {
        let evaluator = CfgEvaluator::for_crate_with_evaluate_unknown_cfg_to_false(
            &**crate_,
            crate_.evaluate_unknown_cfg_to_false(),
            ThreeValuedLogic::True,
        );
        file.psi_node()
            .get_query_attributes_with_evaluator(db, &evaluator, stub.as_ref())
    } else {
        file.psi_node()
            .get_query_attributes(db, Some(crate_), stub.as_ref(), false)
    };
    if attributes.has_atom_attribute(db, "no_core") {
        return Attributes::NoCore;
    }
    if attributes.has_atom_attribute(db, "no_std") {
        return Attributes::NoStd;
    }
    Attributes::None
}

fn file_recursion_limit(db: &RoverDb, file: &RsFile, crate_: &CrateRef) -> i32 {
    let stub = file.stub(db);
    if file_stub_attributes(stub.as_ref(), |it| it.may_have_recursion_limit_attribute())
        == Some(false)
    {
        return DEFAULT_RECURSION_LIMIT as i32;
    }
    let attributes = file
        .psi_node()
        .get_query_attributes(db, Some(crate_), stub.as_ref(), false);
    attributes
        .lookup_string_value_for_key(db, "recursion_limit")
        .and_then(|it| it.parse().ok())
        .unwrap_or(DEFAULT_RECURSION_LIMIT as i32)
}

struct DependenciesDefMaps {
    direct_dependencies: FxHashMap<SmolStr, Arc<CrateDefMap>>,
    all_dependencies: FxHashMap<CratePersistentId, Arc<CrateDefMap>>,
    initial_extern_prelude: FxHashMap<SmolStr, Arc<CrateDefMap>>,
}

fn get_dependencies_def_maps(
    crate_: &CrateRef,
    all_dependencies_def_maps: &FxHashMap<CrateRef, Arc<CrateDefMap>>,
    stdlib_attributes: Attributes,
) -> DependenciesDefMaps {
    let all_dependencies_def_maps_by_id: FxHashMap<CratePersistentId, Arc<CrateDefMap>> =
        all_dependencies_def_maps
            .iter()
            .filter_map(|(crate_, def_map)| Some((crate_.id()?, def_map.clone())))
            .collect();
    let direct_dependencies_by_crate: Vec<(&Dependency, &Arc<CrateDefMap>)> = {
        let mut seen = FxHashMap::default();
        let mut result = Vec::new();
        for dependency in crate_.dependencies() {
            let Some(id) = dependency.crate_.id() else {
                continue;
            };
            let Some(def_map) = all_dependencies_def_maps_by_id.get(&id) else {
                continue;
            };
            match seen.get(&dependency) {
                Some(&index) => result[index] = (dependency, def_map),
                None => {
                    seen.insert(dependency, result.len());
                    result.push((dependency, def_map));
                }
            }
        }
        result
    };
    let direct_dependencies = direct_dependencies_by_crate
        .iter()
        .map(|(dependency, def_map)| (SmolStr::new(&dependency.norm_name), (*def_map).clone()))
        .collect();
    let initial_extern_prelude = direct_dependencies_by_crate
        .iter()
        .filter(|(dependency, _)| {
            should_auto_inject_dependency(crate_, dependency, stdlib_attributes)
        })
        .map(|(dependency, def_map)| (SmolStr::new(&dependency.norm_name), (*def_map).clone()))
        .collect();
    DependenciesDefMaps {
        direct_dependencies,
        all_dependencies: all_dependencies_def_maps_by_id,
        initial_extern_prelude,
    }
}

fn should_auto_inject_dependency(
    crate_: &CrateRef,
    dependency: &Dependency,
    stdlib_attributes: Attributes,
) -> bool {
    if matches!(
        crate_.origin(),
        PackageOrigin::Stdlib | PackageOrigin::StdlibDependency
    ) {
        return true;
    }
    match dependency.crate_.origin() {
        PackageOrigin::Stdlib => {
            let name = dependency.norm_name.as_str();
            ((name == AutoInjectedCrates::STD || name == AutoInjectedCrates::CORE)
                && stdlib_attributes.can_use_stdlib_crate(name))
                || (crate_.kind().is_proc_macro() && name == "proc_macro")
        }
        PackageOrigin::StdlibDependency => false,
        _ => true,
    }
}

/// Finds the prelude based on the edition and root module attributes such as `#[no_std]`. The
/// prelude of the current crate can be overwritten by `#[prelude_import]`. See also:
/// - <https://github.com/rust-lang/rust/blob/master/compiler/rustc_builtin_macros/src/standard_library_imports.rs>
/// - <https://github.com/rust-lang/rust/pull/82217>
fn inject_prelude(def_map: &CrateDefMap) {
    let Some(prelude_crate) = def_map.stdlib_attributes.get_auto_injected_crate() else {
        return;
    };
    let prelude_name = format!("rust_{}", def_map.meta_data.edition.presentation());
    let path = [
        SmolStr::default(),
        SmolStr::new(prelude_crate),
        SmolStr::new_inline("prelude"),
        SmolStr::new(prelude_name),
    ];
    let result = def_map.resolve_path_fp(&def_map.root, &path, ResolveMode::Import, false);
    let [result_item] = result.resolved_def.types.as_slice() else {
        return;
    };
    *def_map.prelude.write() = def_map.try_cast_to_mod_data(result_item, None);
}

/// Rust injects implicit `extern crate std` in every crate root module unless it is a
/// `#![no_std]` crate, in which case `extern crate core` is injected. However, if there is a
/// (unstable?) `#![no_core]` attribute, nothing is injected.
///
/// <https://doc.rust-lang.org/book/using-rust-without-the-standard-library.html>
/// The stdlib itself is `#![no_std]`, and the core is `#![no_core]`.
fn create_extern_crate_std_import(def_map: &CrateDefMap) -> Option<Import> {
    let name = SmolStr::new(def_map.stdlib_attributes.get_auto_injected_crate()?);
    let name_in_scope = if def_map.meta_data.edition == Edition::Edition2015 {
        name.clone()
    } else {
        SmolStr::new_inline("_")
    };
    Some(Import::new(
        def_map.root.clone(),
        vec![name],
        name_in_scope,
        def_map.root.visibility_in_self(),
        false,
        true,
        false,
    ))
}
