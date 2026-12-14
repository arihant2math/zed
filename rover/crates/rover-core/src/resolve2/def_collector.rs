//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve2/DefCollector.kt

use std::cmp::Reverse;
use std::fmt;
use std::sync::{Arc, OnceLock};

use indexmap::IndexMap;
use rayon::prelude::*;
use rover_base::cancel::{
    check_canceled_current, current_cancellation_token, with_cancellation_token,
};
use rover_base::experiments::FeatureOverrides;
use rover_base::openapiext::utils::{UtilsVirtualFileExt, is_unit_test_mode};
use rover_base::stdext::HashCode;
use rover_base::text::TextSize;
use rover_base::vfs::VfsPath;
use rover_cargo::project::workspace::{Edition, PackageOrigin, ProcMacroArtifact};
use rover_db::RoverDb;
use rover_db::stubs::StubTree;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsBlock, RsMacroBody};
use rover_syntax::parser::MacroExpansionContext;
use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;

use crate::crate_::{CratePersistentId, CrateRef};
use crate::macros::errors::MacroExpansionError;
use crate::macros::expanded_macro_storage::MACRO_STORAGE_VERSION;
use crate::macros::expansion_dependencies::{ProcMacroCallSite, with_call_site};
use crate::macros::macro_expander::MacroExpander;
use crate::macros::macro_expansion_manager::{
    MacroExpansionMode, MacroExpansionScope, macro_expansion_manager,
};
use crate::macros::proc::{ProcMacroApplicationService, is_server_process_alive};
use crate::macros::rs_macro_call_data_with_hash::RsMacroCallDataWithHash;
use crate::macros::rs_macro_data::RsMacroData;
use crate::macros::rs_macro_data_with_hash::RsMacroDataWithHash;
use crate::macros::shared_cache::{ExpansionResultOk, MacroExpansionSharedCache};
use crate::macros::{FunctionLikeMacroExpander, MacroCallBody, RsMacroCallData};
use crate::psi::element::{AnyRsMod, PsiElement};
use crate::psi::ext::{
    AnyRsItemsOwner, RsPossibleMacroCallMacroCallBodyExt,
    do_prepare_attribute_proc_macro_call_body, do_prepare_custom_derive_macro_call_body,
};
use crate::psi::rs_file::RsFile;
use crate::psi::rs_psi_factory::RsPsiFactory;
use crate::psi::{KnownProcMacroKind, RsProcMacroKind};
use crate::resolve::scope_entry::Namespaces;
use crate::resolve2::crate_def_map::{
    CrateDefMap, FileId, MacroIndex, ModData, ModPath, PerNs, VisItem, Visibility, VisibilityType,
};
use crate::resolve2::crate_modification_tracker::{ProcMacroCallRecord, RecordedExpansion};
use crate::resolve2::facade_build_def_map::{CollectorContext, is_non_workspace_test_target};
use crate::resolve2::mod_collector::{
    ModCollectorContext, collect_expanded_elements, collect_scope,
    record_child_file_in_unusual_location,
};
use crate::resolve2::mod_collector_base::{MacroCallBodyWithHash, ProcMacroCallLight};
use crate::resolve2::path_resolution::ResolveMode;
use crate::resolve2::util::{DollarCrateMap, RsBlockStubBuilderExt, create_dollar_crate_helper};
use crate::stubs::stub_builder::RsStubBuilder;
use crate::stubs::stub_implementations::RsStubNode;

const CONSIDER_INDETERMINATE_IMPORTS_AS_RESOLVED: bool = false;

/// The maximal depth of glob import chains through which a resolution is propagated.
const MAX_GLOB_IMPORT_DEPTH: u32 = 100;

/// Reversed glob-imports graph: for each target mod, the source mods containing a glob import
/// from it, with the visibility of the import.
type GlobImports = FxHashMap<Arc<ModData>, FxHashMap<Arc<ModData>, Visibility>>;

/// Resolves all imports and expands macros (new items are added to the def map) using a fixed
/// point iteration algorithm.
pub struct DefCollector<'a> {
    db: &'a RoverDb,
    def_map: &'a CrateDefMap,
    /// Its `imports` are the unresolved imports, its `macro_calls` are the macro calls to
    /// expand.
    context: CollectorContext,
    pool: Option<&'a rayon::ThreadPool>,

    /// Reversed glob-imports graph, that is for each module (target mod) stores all modules
    /// (source mods) which contain a glob import to the target mod.
    glob_imports: GlobImports,
    resolved_imports: Vec<Import>,

    macro_expander: FunctionLikeMacroExpander,
    macro_expander_shared: Arc<MacroExpansionSharedCache<MacroExpansionError>>,

    macro_mix_hash_to_order: FxHashMap<HashCode, i32>,

    should_expand_macros: bool,

    recursion_limit: i32,

    /// The files included by the expanded `include!` macro calls.
    included_files: FxHashMap<MacroIndex, FileId>,
}

struct ExpansionInput {
    call: MacroCallInfo,
    def: MacroDefInfo,
    record: Option<RecordSource>,
    /// The attribute macro call to keep unexpanded if the expansion fails.
    fallback: Option<ProcMacroCallInfo>,
}

/// The attribute or derive macro call of a file item an expansion is made for, recorded in
/// [`CrateDefMap::proc_macro_calls`].
struct RecordSource {
    call: ProcMacroCallInfo,
    attr: ProcMacroCallInfoAttrInfo,
    derive_index: i32,
}

struct ExpansionOutput {
    call: MacroCallInfo,
    def: MacroDefInfo,
    record: Option<RecordSource>,
    fallback: Option<ProcMacroCallInfo>,
    /// The stub tree of the expansion; its root is an items owner.
    expanded_file: Option<Arc<StubTree>>,
    expansion: Option<Arc<ExpansionResultOk>>,
    mix_hash: HashCode,
}

impl<'a> DefCollector<'a> {
    pub fn new(
        db: &'a RoverDb,
        def_map: &'a CrateDefMap,
        context: CollectorContext,
        pool: Option<&'a rayon::ThreadPool>,
    ) -> DefCollector<'a> {
        let macro_expander = FunctionLikeMacroExpander::for_crate(db, &context.crate_);
        let should_expand_macros = !is_non_workspace_test_target(&context.crate_)
            && match macro_expansion_manager(db).macro_expansion_mode(db) {
                MacroExpansionMode::Disabled => false,
                MacroExpansionMode::New { scope } => scope != MacroExpansionScope::None,
                MacroExpansionMode::Old => true,
            };
        DefCollector {
            db,
            def_map,
            context,
            pool,
            glob_imports: FxHashMap::default(),
            resolved_imports: Vec::new(),
            macro_expander,
            macro_expander_shared: MacroExpansionSharedCache::get_instance(db),
            macro_mix_hash_to_order: FxHashMap::default(),
            should_expand_macros,
            recursion_limit: def_map.recursion_limit(),
            included_files: FxHashMap::default(),
        }
    }

    pub fn collect(mut self) {
        loop {
            // Have to call it in loop, because macro can expand to two cfg-disabled mods with
            // the same name (the first one will be shadowed).
            remove_invalid_imports_and_macro_calls(self.def_map, &mut self.context);
            sort_imports(&mut self.context.imports);

            self.resolve_imports();
            if !self.expand_macros() {
                break;
            }
        }
        if !self.context.is_hanging_mode() {
            self.def_map.after_built();
        }
    }

    /// Import resolution.
    ///
    /// This is a fixed point algorithm. We resolve imports until no forward progress in
    /// resolving imports is made.
    fn resolve_imports(&mut self) {
        let mut unresolved_imports = std::mem::take(&mut self.context.imports);
        loop {
            let mut has_changed_indeterminate_imports = false;
            let count_before = unresolved_imports.len();
            unresolved_imports.retain_mut(|import| {
                check_canceled_current();
                let status = self.resolve_import(import);
                let remove = match status {
                    PartialResolvedImport::Indeterminate(_) => {
                        if matches!(import.status, PartialResolvedImport::Indeterminate(_))
                            && import.status == status
                        {
                            return true;
                        }
                        import.status = status;
                        if self.record_resolved_import(import) {
                            has_changed_indeterminate_imports = true;
                        }
                        if CONSIDER_INDETERMINATE_IMPORTS_AS_RESOLVED {
                            self.resolved_imports.push(import.clone());
                            true
                        } else {
                            false
                        }
                    }
                    PartialResolvedImport::Resolved(_) => {
                        import.status = status;
                        self.record_resolved_import(import);
                        self.resolved_imports.push(import.clone());
                        true
                    }
                    PartialResolvedImport::Unresolved => false,
                };
                !remove
            });
            let has_resolved_imports = unresolved_imports.len() != count_before;
            if !has_resolved_imports && !has_changed_indeterminate_imports {
                break;
            }
        }
        unresolved_imports.append(&mut self.context.imports);
        self.context.imports = unresolved_imports;
    }

    fn resolve_import(&self, import: &Import) -> PartialResolvedImport {
        if import.is_extern_crate {
            let [extern_crate_name] = import.use_path.as_slice() else {
                tracing::error!("Unexpected extern crate import path: {import}");
                return PartialResolvedImport::Unresolved;
            };
            let Some(extern_crate_def_map) = self
                .def_map
                .resolve_extern_crate_as_def_map(extern_crate_name)
            else {
                return PartialResolvedImport::Unresolved;
            };
            let def = extern_crate_def_map
                .root_as_per_ns
                .adjust(&import.visibility, true);
            return PartialResolvedImport::Resolved(def);
        }

        let result = self.def_map.resolve_path_fp(
            &import.containing_mod,
            &import.use_path,
            ResolveMode::Import,
            import.visibility.is_invisible(),
        );
        let per_ns = result.resolved_def;

        if !result.reached_fixed_point || per_ns.is_empty() {
            return PartialResolvedImport::Unresolved;
        }

        // For path `mod1::mod2::mod3::foo`, if any of `mod1`, ..., `mod3` is from another crate,
        // then the def map of that crate is already completely filled.
        if result.visited_other_crate {
            return PartialResolvedImport::Resolved(per_ns);
        }

        let is_resolved_in_all_namespaces = per_ns.has_all_namespaces();
        let is_resolved_glob_import = import.is_glob && !per_ns.types.is_empty();
        if is_resolved_in_all_namespaces || is_resolved_glob_import {
            PartialResolvedImport::Resolved(per_ns)
        } else {
            PartialResolvedImport::Indeterminate(per_ns)
        }
    }

    fn record_resolved_import(&mut self, import: &Import) -> bool {
        let def = match &import.status {
            PartialResolvedImport::Resolved(per_ns)
            | PartialResolvedImport::Indeterminate(per_ns) => per_ns,
            PartialResolvedImport::Unresolved => {
                tracing::error!("Expected resolved import: {import}");
                return false;
            }
        };

        if import.is_glob {
            self.record_resolved_glob_import(import, def)
        } else {
            self.record_resolved_named_import(import, def)
        }
    }

    #[allow(clippy::mutable_key_type)]
    fn record_resolved_glob_import(&mut self, import: &Import, def: &PerNs) -> bool {
        let mut mods_or_enums = def.types.iter().filter(|it| it.is_mod_or_enum);
        let (Some(types), None) = (mods_or_enums.next(), mods_or_enums.next()) else {
            // An indeterminate glob import may have only found values so far (the module can be
            // added to the scope later by another glob import).
            if is_unit_test_mode() && !def.types.is_empty() {
                panic!("Glob import from not module or enum: {import}");
            }
            return false;
        };

        let Some(target_mod) = self
            .def_map
            .try_cast_to_mod_data(types, self.context.hanging_mod_data.as_ref())
        else {
            return false;
        };
        let containing_mod = &import.containing_mod;
        if import.is_prelude {
            *self.def_map.prelude.write() = Some(target_mod);
            true
        } else if target_mod.crate_ == self.def_map.crate_ {
            // Glob import from the same crate => we do an initial import, and then need to
            // propagate any further additions.
            let items = target_mod.get_visible_items(|it| it.is_visible_from_mod(containing_mod));
            let changed = self.update(containing_mod, &items, &import.visibility, ImportType::Glob);

            if !self.context.is_hanging_mode() {
                // See `CrateDefMap::has_transitive_glob_import`.
                self.def_map.glob_import_graph.write().record_glob_import(
                    containing_mod,
                    &target_mod,
                    import.visibility.clone(),
                );
            }

            // Record the glob import in case we add further items.
            let glob_imports = self.glob_imports.entry(target_mod).or_default();
            let is_existing_more_permissive = glob_imports
                .get(containing_mod)
                .is_some_and(|existing| existing.is_strictly_more_permissive(&import.visibility));
            if !is_existing_more_permissive {
                glob_imports.insert(containing_mod.clone(), import.visibility.clone());
            }
            changed
        } else {
            // Glob import from another crate => we can just import everything once.
            let items = target_mod.get_visible_items(Visibility::is_visible_from_other_crate);
            self.update(containing_mod, &items, &import.visibility, ImportType::Glob)
        }
    }

    fn record_resolved_named_import(&mut self, import: &Import, def: &PerNs) -> bool {
        let containing_mod = &import.containing_mod;
        let name = &import.name_in_scope;

        // Extern crates in the crate root are special-cased to insert entries into the extern
        // prelude: https://github.com/rust-lang/rust/pull/54658
        if import.is_extern_crate
            && containing_mod.is_crate_root()
            && name != "_"
            && !self.context.is_hanging_mode()
        {
            if let [types] = def.types.as_slice() {
                if let Some(extern_crate_def_map) = self.def_map.get_def_map(types.path.crate_) {
                    let crate_ = extern_crate_def_map.crate_;
                    self.def_map
                        .extern_prelude
                        .write()
                        .insert(name.clone(), crate_);
                    self.def_map
                        .extern_crates_in_root
                        .write()
                        .insert(name.clone(), crate_);
                }
            } else {
                tracing::error!("Unexpected PerNs.types for extern crate import: {import}");
            }
        }

        let def_with_adjusted_visible = def.map_items(|it| {
            if it.visibility.is_invisible() || it.visibility.is_visible_from_mod(containing_mod) {
                it.clone()
            } else {
                VisItem {
                    visibility: Visibility::Invisible,
                    ..it.clone()
                }
            }
        });
        self.update(
            containing_mod,
            &[(name.clone(), def_with_adjusted_visible)],
            &import.visibility,
            ImportType::Named,
        )
    }

    /// `resolutions` were added (imported or expanded from macro) to `mod_data` with
    /// `visibility`. We update [`ModData::visible_items`] and propagate `resolutions` to modules
    /// which have a glob import from `mod_data`.
    fn update(
        &self,
        mod_data: &Arc<ModData>,
        resolutions: &[(SmolStr, PerNs)],
        visibility: &Visibility,
        import_type: ImportType,
    ) -> bool {
        update(
            &self.glob_imports,
            mod_data,
            resolutions,
            visibility,
            import_type,
        )
    }

    fn expand_macros(&mut self) -> bool {
        if !self.should_expand_macros {
            return false;
        }
        let mut macros_to_expand_in_parallel = Vec::new();
        let mut macro_calls_to_expand = std::mem::take(&mut self.context.macro_calls);
        let changed = in_place_remove_if(&mut macro_calls_to_expand, |calls, index| {
            check_canceled_current();
            let remove = if self.try_expand_include_macro_call(&calls[index]) {
                true
            } else {
                match &mut calls[index] {
                    MacroCallInfoBase::Macro(call) => {
                        self.prepare_macro_call(call, &mut macros_to_expand_in_parallel)
                    }
                    MacroCallInfoBase::ProcMacro(call) => {
                        self.prepare_proc_macro_call(call, &mut macros_to_expand_in_parallel)
                    }
                }
            };
            // Macro calls collected from `include!`-ed files are expanded in the same pass.
            calls.append(&mut self.context.macro_calls);
            remove
        });
        macro_calls_to_expand.append(&mut self.context.macro_calls);
        self.context.macro_calls = macro_calls_to_expand;
        self.expand_macros_in_parallel(macros_to_expand_in_parallel);
        changed
    }

    fn prepare_macro_call(
        &self,
        call: &MacroCallInfo,
        macros_to_expand: &mut Vec<ExpansionInput>,
    ) -> bool {
        let Some(def) = self
            .def_map
            .resolve_macro_call_to_macro_def_info(
                &call.containing_mod,
                &call.path,
                &call.macro_index,
            )
            .filter(|it| it.proc_macro_kind() == call.body.kind())
        else {
            return false;
        };
        macros_to_expand.push(ExpansionInput {
            call: call.clone(),
            def,
            record: None,
            fallback: None,
        });
        true
    }

    /// Whether the expansions of `call` are recorded in [`CrateDefMap::proc_macro_calls`]: it
    /// is an item of a file of a workspace crate, whose body is hashed as a whole.
    fn records_proc_macro_call(&self, call: &ProcMacroCallInfo) -> bool {
        call.depth == 0
            && call.call_site.is_some()
            && call.body_hash.is_some()
            && !call.containing_mod.is_block
            && !self.context.is_hanging_mode()
            && self.context.crate_.origin() == PackageOrigin::Workspace
    }

    fn prepare_proc_macro_call(
        &mut self,
        call: &mut ProcMacroCallInfo,
        macros_to_expand: &mut Vec<ExpansionInput>,
    ) -> bool {
        // If all attrs are identity, we expand nothing. Otherwise, we expand all attrs (even
        // identity ones). We could expand only the first non-identity macro, but then it would be
        // harder to remove the correct attribute in `lower_body`, and it makes little sense to
        // skip the expansion of the first attribute if we still need to expand the next ones.
        let mut has_attr_macro = false;
        let mut has_non_identity_attr_macro_to_expand = false;
        for attr in &mut call.attrs {
            if attr.resolved.is_some() {
                continue;
            }
            let kind = attr.proc_macro_kind();
            if call.attr_macro_failed && kind == RsProcMacroKind::Attribute {
                continue;
            }
            let def = match self.def_map.resolve_macro_call_to_macro_def_info(
                &call.containing_mod,
                &attr.path,
                &call.macro_index,
            ) {
                Some(MacroDefInfo::Proc(def)) if def.proc_macro_kind == kind => def,
                _ if kind == RsProcMacroKind::Attribute => return false,
                _ => continue,
            };
            let treat_as_builtin_attr = def.kind.treat_as_builtin_attr();
            attr.resolved = Some(def);
            if kind == RsProcMacroKind::Attribute {
                has_attr_macro = true;
                if !treat_as_builtin_attr {
                    has_non_identity_attr_macro_to_expand = true;
                    break;
                }
            }
        }

        let has_derives = call
            .attrs
            .iter()
            .any(|it| it.proc_macro_kind() == RsProcMacroKind::Derive);
        if !call.attr_macro_failed
            && (has_non_identity_attr_macro_to_expand || has_attr_macro && has_derives)
        {
            let Some(attr) = call.attrs.first() else {
                return true;
            };
            let Some(prepared_call) =
                call.into_macro_call_info(self.db, &self.context.crate_, attr, 0)
            else {
                return true;
            };
            let Some(resolved) = attr.resolved.clone() else {
                tracing::error!("The first attribute of a proc macro call is unresolved: {call}");
                return true;
            };
            let record = self.records_proc_macro_call(call).then(|| RecordSource {
                call: call.without_body(),
                attr: attr.clone(),
                derive_index: 0,
            });
            let fallback = call.original_item.is_some() || !call.original_impls.is_empty();
            macros_to_expand.push(ExpansionInput {
                call: prepared_call,
                def: MacroDefInfo::Proc(resolved),
                record,
                fallback: fallback.then(|| call.take()),
            });
            true
        } else {
            if !call.expanded_as_identity
                && call
                    .attrs
                    .iter()
                    .any(|it| it.proc_macro_kind() == RsProcMacroKind::Attribute)
            {
                call.expanded_as_identity = true;
                self.treat_as_identity_macro(call);
            }
            for index in 0..call.attrs.len() {
                let attr = &call.attrs[index];
                if attr.proc_macro_kind() != RsProcMacroKind::Derive || attr.expanded {
                    continue;
                }
                let Some(resolved) = attr.resolved.clone() else {
                    continue;
                };
                let Some(prepared_call) = call.into_macro_call_info(
                    self.db,
                    &self.context.crate_,
                    attr,
                    attr.derive_index,
                ) else {
                    continue;
                };
                let record = self.records_proc_macro_call(call).then(|| RecordSource {
                    call: call.without_body(),
                    attr: attr.clone(),
                    derive_index: attr.derive_index,
                });
                macros_to_expand.push(ExpansionInput {
                    call: prepared_call,
                    def: MacroDefInfo::Proc(resolved),
                    record,
                    fallback: None,
                });
                call.attrs[index].expanded = true;
            }
            call.attrs
                .iter()
                .filter(|it| it.proc_macro_kind() == RsProcMacroKind::Derive)
                .all(|it| it.expanded)
        }
    }

    fn treat_as_identity_macro(&self, call: &ProcMacroCallInfo) {
        for fingerprint in &call.original_impls {
            self.def_map.add_impl(fingerprint, &call.containing_mod);
        }
        let Some((vis_item, namespaces, proc_macro_kind)) = &call.original_item else {
            return;
        };

        // See also `ModCollector::collect_simple_item`.
        let per_ns = PerNs::from(vis_item.clone(), *namespaces);
        let name = vis_item.name().clone();
        self.update(
            &call.containing_mod,
            &[(name.clone(), per_ns)],
            &vis_item.visibility,
            ImportType::Named,
        );
        if let Some(proc_macro_kind) = proc_macro_kind {
            call.containing_mod
                .proc_macros
                .write()
                .insert(name, *proc_macro_kind);
        }
    }

    fn expand_macros_in_parallel(&mut self, macros: Vec<ExpansionInput>) {
        if macros.is_empty() {
            return;
        }
        let batches = split_in_ordered_batches(macros);

        let result: Vec<Vec<ExpansionOutput>> = match self.pool {
            Some(pool) => {
                let token = current_cancellation_token();
                let overrides = FeatureOverrides::current();
                let this = &*self;
                pool.install(|| {
                    batches
                        .into_par_iter()
                        .with_max_len(1)
                        .map(|batch| {
                            overrides.scope(|| {
                                with_cancellation_token(token.clone(), || {
                                    this.expand_macros_in_batch(batch)
                                })
                            })
                        })
                        .collect()
                })
            }
            None => batches
                .into_iter()
                .map(|batch| self.expand_macros_in_batch(batch))
                .collect(),
        };
        for output in result.into_iter().flatten() {
            self.record_expansion(output);
        }
    }

    fn expand_macros_in_batch(&self, batch: Vec<ExpansionInput>) -> Vec<ExpansionOutput> {
        self.invalidate_stateful_expansions(&batch);
        batch
            .into_iter()
            .filter_map(
                |ExpansionInput {
                     call,
                     def,
                     record,
                     fallback,
                 }| {
                    let output = self.expand_macro(call, def)?;
                    Some(ExpansionOutput {
                        record,
                        fallback,
                        ..output
                    })
                },
            )
            .collect()
    }

    /// Procedural macros may keep state between invocations: e.g. `#[enum_dispatch]` on a
    /// trait records the trait for `#[enum_dispatch]` on an enum, `#[napi]` on a struct for
    /// `#[napi]` on its impls. All calls of a proc macro library are sent to the same server
    /// process, which keeps the state. But if a call has to be expanded while other attribute
    /// macro calls of the library (`batch` holds the calls of a library in the source order,
    /// see [`split_in_ordered_batches`]) are cached from a process that is gone, the new
    /// process has not seen them, so all of them are expanded again.
    fn invalidate_stateful_expansions(&self, batch: &[ExpansionInput]) {
        let hashes: Vec<HashCode> = batch
            .iter()
            .filter(|it| {
                matches!(it.def, MacroDefInfo::Proc(_))
                    && it.call.body.kind() == RsProcMacroKind::Attribute
            })
            .filter_map(|it| self.mix_hash(&it.call, &it.def))
            .collect();
        if hashes.len() < 2 {
            return;
        }
        let cache = &self.macro_expander_shared;
        let (cached, to_expand): (Vec<HashCode>, Vec<HashCode>) = hashes
            .iter()
            .partition(|hash| cache.get_expansion_if_cached(**hash).is_some());
        let state_is_lost = !to_expand.is_empty()
            && cached.iter().any(|hash| {
                cache
                    .dependencies(*hash)
                    .and_then(|it| it.server_process())
                    .is_none_or(|process| !is_server_process_alive(process))
            });
        if !state_is_lost {
            return;
        }
        for hash in cached {
            cache.invalidate(hash);
        }
    }

    fn mix_hash(&self, call: &MacroCallInfo, def: &MacroDefInfo) -> Option<HashCode> {
        self.macro_data(call, def).map(|(_, _, mix_hash)| mix_hash)
    }

    fn macro_data(&self, call: &MacroCallInfo, def: &MacroDefInfo) -> Option<MacroData> {
        macro_data(self.db, self.def_map, &self.context.crate_, call, def)
    }

    fn expand_macro(&self, call: MacroCallInfo, def: MacroDefInfo) -> Option<ExpansionOutput> {
        let (def_data, call_data, mix_hash) = self.macro_data(&call, &def)?;
        let call_site = match def_data.data {
            RsMacroData::Proc(_) => proc_macro_call_site(self.db, &call),
            _ => None,
        };
        with_call_site(call_site, || {
            self.expand_macro_with(call, def, &def_data.data, &call_data.data, mix_hash)
        })
    }

    fn expand_macro_with(
        &self,
        call: MacroCallInfo,
        def: MacroDefInfo,
        def_data: &RsMacroData,
        call_data: &RsMacroCallData,
        mix_hash: HashCode,
    ) -> Option<ExpansionOutput> {
        if matches!(def_data, RsMacroData::Proc(_))
            && matches!(call_data.macro_body, MacroCallBody::FunctionLike { .. })
            && !ProcMacroApplicationService::is_function_like_enabled()
        {
            return None;
        }

        let expansion = if call.containing_mod.is_block {
            self.expand_macro_in_block(call_data, def_data, mix_hash)
                .map(|(expanded_file, expansion)| (Some(expanded_file), expansion))
        } else {
            self.macro_expander_shared
                .create_expansion_stub(
                    mix_hash,
                    || {
                        self.macro_expander
                            .expand_macro_as_text_with_err(self.db, def_data, call_data)
                    },
                    |text| build_expansion_stub(self.db, text),
                )
                .ok()
        };
        let (expanded_file, expansion) = match expansion {
            Some((expanded_file, expansion)) => (expanded_file, Some(expansion)),
            None => (None, None),
        };
        Some(ExpansionOutput {
            call,
            def,
            record: None,
            fallback: None,
            expanded_file,
            expansion,
            mix_hash,
        })
    }

    /// ```text
    /// fn main() {
    ///     // should be expanded in statement context
    ///     gen!();
    /// }
    /// ```
    fn expand_macro_in_block(
        &self,
        call_data: &RsMacroCallData,
        def_data: &RsMacroData,
        mix_hash: HashCode,
    ) -> Option<(Arc<StubTree>, Arc<ExpansionResultOk>)> {
        let expansion = self
            .macro_expander_shared
            .cached_expand(mix_hash, || {
                self.macro_expander
                    .expand_macro_as_text_with_err(self.db, def_data, call_data)
            })
            .ok()?;
        let macro_expansion_context = MacroExpansionContext::Stmt;
        let expanded_text =
            macro_expansion_context.prepare_expanded_text_for_parsing(&expansion.text);
        let expanded_file = RsPsiFactory::new().create_file(&expanded_text);
        let expanded_block = expanded_file
            .syntax(self.db)
            .descendants()
            .skip(1)
            .find_map(RsBlock::cast)?;
        let expanded_stub = expanded_block.build_stub()?;
        let start_offset = u32::from(macro_expansion_context.expansion_file_start_offset());
        Some((
            Arc::new(expanded_stub),
            Arc::new(expansion.shift_dst_ranges_right(start_offset)),
        ))
    }

    fn record_expansion(&mut self, result: ExpansionOutput) {
        let ExpansionOutput {
            call,
            def,
            record,
            fallback,
            expanded_file,
            expansion,
            mix_hash,
        } = result;
        if let Some(record) = record {
            self.record_proc_macro_call(record, mix_hash);
        }

        // If the expansion is `None`, we still need to record the `mix_hash` <-> `macro_index`
        // mapping in order to propagate a proper error in
        // `get_reason_why_expansion_file_not_found`.
        self.record_expansion_file_name(&call, mix_hash);
        if let Some(dependencies) = self.macro_expander_shared.dependencies(mix_hash) {
            self.def_map
                .tracked_files
                .write()
                .extend(dependencies.files().map(VfsPath::new_local));
        }
        let Some(expansion) = expansion else {
            if let Some(fallback) = fallback {
                self.fall_back_to_original_item(fallback);
            }
            return;
        };
        let Some(expanded_file) = expanded_file else {
            return;
        };
        let Some(scope) = RsStubNode::root(&expanded_file) else {
            return;
        };

        let dollar_crate_helper = create_dollar_crate_helper(&call, &def, &expansion);
        let db = self.db;
        let Some(mut context) = self.get_mod_collector_context_for_expanded_elements(&call) else {
            return;
        };
        collect_expanded_elements(db, scope, &call, &mut context, dollar_crate_helper.as_ref());
    }

    fn record_proc_macro_call(&self, source: RecordSource, mix_hash: HashCode) {
        let RecordSource {
            call,
            attr,
            derive_index,
        } = source;
        let Some(body_hash) = call.body_hash else {
            return;
        };
        let expansion = RecordedExpansion {
            attr,
            derive_index,
            mix_hash,
        };
        self.def_map
            .proc_macro_calls
            .write()
            .entry(call.macro_index.clone())
            .or_insert_with(|| ProcMacroCallRecord::new(call, body_hash))
            .expansions
            .push(expansion);
    }

    /// Keeps the item of an attribute macro call whose expansion failed: the call is collected
    /// again with its attribute macros treated as identity ones, so that the item is declared
    /// and its derives are expanded.
    fn fall_back_to_original_item(&mut self, mut call: ProcMacroCallInfo) {
        if !self.context.is_hanging_mode() {
            self.def_map
                .failed_attr_macro_calls
                .write()
                .insert(call.macro_index.clone());
        }
        call.attr_macro_failed = true;
        self.context
            .macro_calls
            .push(MacroCallInfoBase::ProcMacro(call));
    }

    fn record_expansion_file_name(&mut self, call: &MacroCallInfo, mix_hash: HashCode) {
        if self.context.is_hanging_mode() {
            return;
        }
        let order = self.macro_mix_hash_to_order.entry(mix_hash).or_insert(0);
        *order += 1;
        let expansion_name: Arc<str> =
            format!("{mix_hash}_{order}_{MACRO_STORAGE_VERSION}.rs").into();
        let light_info = MacroCallLightInfo {
            containing_mod: call.containing_mod.clone(),
            macro_index: call.macro_index.clone(),
            kind: call.body.kind(),
        };
        self.def_map
            .macro_call_to_expansion_name
            .write()
            .insert(call.macro_index.clone(), expansion_name.clone());
        self.def_map
            .expansion_name_to_macro_call
            .write()
            .insert(expansion_name, light_info);
    }

    fn try_expand_include_macro_call(&mut self, call: &MacroCallInfoBase) -> bool {
        // TODO: Actually resolve the macro instead of checking its name.
        match call {
            MacroCallInfoBase::Macro(call)
                if call.path.last().is_some_and(|it| it == "include") =>
            {
                self.expand_include_macro_call(call);
                true
            }
            _ => false,
        }
    }

    fn expand_include_macro_call(&mut self, call: &MacroCallInfo) {
        let db = self.db;
        let Some(containing_file) = call
            .containing_file_id
            .and_then(|file_id| db.vfs().file(file_id))
        else {
            return;
        };
        let MacroCallBody::FunctionLike { text: include_path } = &call.body else {
            return;
        };
        let Some(parent_directory) = containing_file.parent() else {
            return;
        };
        let including_file = parent_directory.find_file_by_maybe_relative_path(include_path);
        let including_rs_file =
            including_file.and_then(|file| RsFile::from_file_id(db, file.file_id()));
        if let Some(including_file) = &including_file {
            let file_id = including_file.file_id();
            if self.is_recursive_include(call, file_id) {
                return;
            }
            self.included_files
                .insert(call.macro_index.clone(), file_id);
        }
        if let Some(including_rs_file) = including_rs_file {
            let scope = AnyRsItemsOwner::from(AnyRsMod::from(including_rs_file));
            let Some(mut context) = self.get_mod_collector_context_for_expanded_elements(call)
            else {
                return;
            };
            collect_scope(
                db,
                &scope,
                &call.containing_mod,
                &mut context,
                call.macro_index.clone(),
                None,
                Some(call.macro_index.clone()),
                true,
            );
        } else if !self.context.is_hanging_mode() {
            let file_path = parent_directory.path().join(include_path);
            self.def_map.missed_files.write().push(file_path);
        }
        if let Some(including_file) = including_file {
            record_child_file_in_unusual_location(
                db,
                &call.containing_mod,
                including_file.file_id(),
            );
        }
    }

    /// Whether `call` is (transitively) inside the file it includes. Such an inclusion would
    /// recurse until the recursion limit, so it is not expanded.
    fn is_recursive_include(&self, call: &MacroCallInfo, included_file: FileId) -> bool {
        if call.containing_file_id == Some(included_file) {
            return true;
        }
        let indices = &call.macro_index.indices;
        (1..indices.len()).any(|len| {
            self.included_files
                .get(&MacroIndex::new(&indices[..len]))
                .is_some_and(|&file| file == included_file)
        })
    }

    #[allow(clippy::mutable_key_type)]
    fn get_mod_collector_context_for_expanded_elements(
        &mut self,
        call: &MacroCallInfo,
    ) -> Option<ModCollectorContext<'_>> {
        if call.depth >= self.recursion_limit {
            return None;
        }
        let glob_imports = &self.glob_imports;
        Some(ModCollectorContext::new_with_on_add_item(
            self.def_map,
            &mut self.context,
            call.depth + 1,
            Box::new(move |mod_data, name, per_ns, visibility| {
                on_add_item(glob_imports, mod_data, name, per_ns, visibility)
            }),
        ))
    }
}

#[allow(clippy::mutable_key_type)]
fn on_add_item(
    glob_imports: &GlobImports,
    mod_data: &Arc<ModData>,
    name: &str,
    per_ns: PerNs,
    visibility: &Visibility,
) -> bool {
    update(
        glob_imports,
        mod_data,
        &[(SmolStr::new(name), per_ns)],
        visibility,
        ImportType::Named,
    )
}

#[allow(clippy::mutable_key_type)]
fn update(
    glob_imports: &GlobImports,
    mod_data: &Arc<ModData>,
    resolutions: &[(SmolStr, PerNs)],
    visibility: &Visibility,
    import_type: ImportType,
) -> bool {
    update_recursive(
        glob_imports,
        mod_data,
        resolutions,
        visibility,
        import_type,
        0,
    )
}

/// All resolutions are imported with `visibility`, the visibilities in the `PerNs` values are
/// ignored and overwritten.
#[allow(clippy::mutable_key_type)]
fn update_recursive(
    glob_imports: &GlobImports,
    mod_data: &Arc<ModData>,
    resolutions: &[(SmolStr, PerNs)],
    visibility: &Visibility,
    import_type: ImportType,
    depth: u32,
) -> bool {
    if depth > MAX_GLOB_IMPORT_DEPTH {
        tracing::error!("infinite recursion in glob imports!");
        return false;
    }

    let resolutions_new: Vec<(SmolStr, PerNs)> = resolutions
        .iter()
        .filter(|(name, def)| {
            if name != "_" {
                let def_adjusted = def
                    .adjust(visibility, import_type == ImportType::Named)
                    .adjust_multiresolve();
                push_resolution_from_import(mod_data, name, def_adjusted)
            } else {
                // TODO: What if `def` is not a trait?
                push_trait_resolution_from_import(mod_data, def, visibility)
            }
        })
        .cloned()
        .collect();
    if resolutions_new.is_empty() {
        return false;
    }

    if let Some(glob_importing_mods) = glob_imports.get(mod_data) {
        for (glob_importing_mod, glob_import_vis) in glob_importing_mods {
            // We know all resolutions have the same `visibility`, so we just need to check that
            // once.
            if !visibility.is_visible_from_mod(glob_importing_mod) {
                continue;
            }
            update_recursive(
                glob_imports,
                glob_importing_mod,
                &resolutions_new,
                glob_import_vis,
                ImportType::Glob,
                depth + 1,
            );
        }
    }
    true
}

fn push_trait_resolution_from_import(
    mod_data: &ModData,
    def: &PerNs,
    visibility: &Visibility,
) -> bool {
    debug_assert!(!def.is_empty());
    let mut changed = false;
    let mut unnamed_trait_imports = mod_data.unnamed_trait_imports.write();
    for trait_ in &def.types {
        if trait_.is_mod_or_enum {
            continue;
        }
        let should_record = unnamed_trait_imports
            .get(&trait_.path)
            .is_none_or(|old_visibility| visibility.is_strictly_more_permissive(old_visibility));
        if should_record {
            unnamed_trait_imports.insert(trait_.path.clone(), visibility.clone());
            changed = true;
        }
    }
    changed
}

#[derive(Debug, Clone)]
pub struct Import {
    pub containing_mod: Arc<ModData>,
    pub use_path: Vec<SmolStr>,
    pub name_in_scope: SmolStr,
    pub visibility: Visibility,
    pub is_glob: bool,
    pub is_extern_crate: bool,
    /// `#[prelude_import]`
    pub is_prelude: bool,
    pub status: PartialResolvedImport,
}

impl Import {
    pub fn new(
        containing_mod: Arc<ModData>,
        use_path: Vec<SmolStr>,
        name_in_scope: SmolStr,
        visibility: Visibility,
        is_glob: bool,
        is_extern_crate: bool,
        is_prelude: bool,
    ) -> Import {
        Import {
            containing_mod,
            use_path,
            name_in_scope,
            visibility,
            is_glob,
            is_extern_crate,
            is_prelude,
            status: PartialResolvedImport::Unresolved,
        }
    }
}

impl fmt::Display for Import {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let visibility = match &self.visibility {
            Visibility::Public => "pub ".to_owned(),
            Visibility::Restricted(_) => match self.visibility.in_mod() {
                Some(in_mod) if Arc::ptr_eq(&in_mod, &self.containing_mod) => String::new(),
                Some(in_mod) if in_mod.is_crate_root() => "pub(crate) ".to_owned(),
                Some(in_mod) => format!("pub(in {in_mod}) "),
                None => String::new(),
            },
            Visibility::Invisible => "invisible ".to_owned(),
            Visibility::CfgDisabled => "#[cfg(false)] ".to_owned(),
        };
        let use_ = if self.is_extern_crate {
            "extern crate"
        } else {
            "use"
        };
        let glob = if self.is_glob { "::*" } else { "" };
        let alias = if self.is_glob || self.use_path.last() == Some(&self.name_in_scope) {
            String::new()
        } else {
            format!(" as {}", self.name_in_scope)
        };
        write!(
            f,
            "`{visibility}{use_} {}{glob}{alias};` in {}",
            self.use_path.join("::"),
            self.containing_mod.path
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ImportType {
    Named,
    Glob,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum PartialResolvedImport {
    /// None of any namespaces is resolved.
    Unresolved,

    /// One of namespaces is resolved.
    Indeterminate(PerNs),

    /// All namespaces are resolved, OR it came from another crate.
    Resolved(PerNs),
}

#[derive(Debug, Clone)]
pub enum MacroDefInfo {
    Decl(Arc<DeclMacroDefInfo>),
    Decl2(Arc<DeclMacro2DefInfo>),
    Proc(Arc<ProcMacroDefInfo>),
}

impl MacroDefInfo {
    pub fn crate_(&self) -> CratePersistentId {
        match self {
            MacroDefInfo::Decl(def) => def.crate_,
            MacroDefInfo::Decl2(def) => def.crate_,
            MacroDefInfo::Proc(def) => def.crate_,
        }
    }

    pub fn path(&self) -> &ModPath {
        match self {
            MacroDefInfo::Decl(def) => &def.path,
            MacroDefInfo::Decl2(def) => &def.path,
            MacroDefInfo::Proc(def) => &def.path,
        }
    }

    pub fn proc_macro_kind(&self) -> RsProcMacroKind {
        match self {
            MacroDefInfo::Decl(_) | MacroDefInfo::Decl2(_) => RsProcMacroKind::FunctionLike,
            MacroDefInfo::Proc(def) => def.proc_macro_kind,
        }
    }
}

#[derive(Debug)]
pub struct DeclMacroDefInfo {
    pub crate_: CratePersistentId,
    pub path: ModPath,
    pub macro_index: MacroIndex,
    body_text: String,
    pub body_hash: HashCode,
    pub has_macro_export: bool,
    pub has_local_inner_macros: bool,
    pub has_rustc_builtin_macro: bool,
    pub edition: Edition,
    body: OnceLock<Option<RsMacroBody>>,
}

impl DeclMacroDefInfo {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        crate_: CratePersistentId,
        path: ModPath,
        macro_index: MacroIndex,
        body_text: String,
        body_hash: HashCode,
        has_macro_export: bool,
        has_local_inner_macros: bool,
        has_rustc_builtin_macro: bool,
        edition: Edition,
    ) -> DeclMacroDefInfo {
        DeclMacroDefInfo {
            crate_,
            path,
            macro_index,
            body_text,
            body_hash,
            has_macro_export,
            has_local_inner_macros,
            has_rustc_builtin_macro,
            edition,
            body: OnceLock::new(),
        }
    }

    /// Lazy because usually it should not be used (thanks to the macro expansion cache).
    pub fn body(&self) -> Option<RsMacroBody> {
        self.body
            .get_or_init(|| RsPsiFactory::new().create_macro_body(&self.body_text))
            .clone()
    }
}

#[derive(Debug)]
pub struct DeclMacro2DefInfo {
    pub crate_: CratePersistentId,
    pub path: ModPath,
    body_text: String,
    pub body_hash: HashCode,
    pub has_rustc_builtin_macro: bool,
    pub edition: Edition,
    body: OnceLock<Option<RsMacroBody>>,
}

impl DeclMacro2DefInfo {
    pub fn new(
        crate_: CratePersistentId,
        path: ModPath,
        body_text: String,
        body_hash: HashCode,
        has_rustc_builtin_macro: bool,
        edition: Edition,
    ) -> DeclMacro2DefInfo {
        DeclMacro2DefInfo {
            crate_,
            path,
            body_text,
            body_hash,
            has_rustc_builtin_macro,
            edition,
            body: OnceLock::new(),
        }
    }

    /// Lazy because usually it should not be used (thanks to the macro expansion cache).
    pub fn body(&self) -> Option<RsMacroBody> {
        self.body
            .get_or_init(|| RsPsiFactory::new().create_macro_body(&self.body_text))
            .clone()
    }

    /// The body of the macro in the `macro_rules!` syntax.
    pub fn body_text(&self) -> &str {
        &self.body_text
    }
}

#[derive(Debug, Clone)]
pub struct ProcMacroDefInfo {
    pub crate_: CratePersistentId,
    pub path: ModPath,
    pub proc_macro_kind: RsProcMacroKind,
    pub proc_macro_artifact: Option<ProcMacroArtifact>,
    pub kind: KnownProcMacroKind,
}

#[derive(Debug, Clone)]
pub enum MacroCallInfoBase {
    Macro(MacroCallInfo),
    ProcMacro(ProcMacroCallInfo),
}

impl MacroCallInfoBase {
    pub fn containing_mod(&self) -> &Arc<ModData> {
        match self {
            MacroCallInfoBase::Macro(call) => &call.containing_mod,
            MacroCallInfoBase::ProcMacro(call) => &call.containing_mod,
        }
    }
}

/// Used for all non-bang proc macro calls (including cases when there is a single attribute on
/// an item).
///
/// In the example it can be an attr or a derive macro call depending on the resolve result of
/// `attr1`. See `RS_HARDCODED_PROC_MACRO_ATTRIBUTES`.
/// ```text
/// #[attr1]
/// #[derive(Derive1)]
/// struct Foo {}
/// ```
#[derive(Debug, Clone)]
pub struct ProcMacroCallInfo {
    pub containing_mod: Arc<ModData>,
    pub macro_index: MacroIndex,
    pub attrs: Vec<ProcMacroCallInfoAttrInfo>,
    body: String,
    /// `None` means that the body contains `#[cfg_attr]`, hence the hash should be computed
    /// from the lowered body.
    pub(crate) body_hash: Option<HashCode>,
    depth: i32,
    dollar_crate_map: DollarCrateMap,

    end_of_attrs_offset: i32,
    fixup_rust_syntax_errors: bool,

    /// `Some` if we can fall back to the item (`RsProcMacroPsiUtil::can_fall_back_attr_macro_to_original_item`).
    pub original_item: Option<(VisItem, Namespaces, Option<RsProcMacroKind>)>,
    /// The fingerprints of the cfg-enabled impls of the item, recorded in the def map if the
    /// item falls back to the original one.
    pub original_impls: Vec<SmolStr>,

    pub expanded_as_identity: bool,
    /// Whether the expansion of the attribute macro failed, so the attribute macros are
    /// treated as identity ones.
    attr_macro_failed: bool,

    pub call_site: Option<MacroCallSite>,
}

#[derive(Debug, Clone)]
pub struct ProcMacroCallInfoAttrInfo {
    pub path: Vec<SmolStr>,
    /// -1 for derive macros.
    pub index: i32,
    /// -1 for attr macros.
    pub derive_index: i32,
    pub resolved: Option<Arc<ProcMacroDefInfo>>,
    pub expanded: bool,
}

impl ProcMacroCallInfoAttrInfo {
    pub fn new(path: Vec<SmolStr>, index: i32, derive_index: i32) -> ProcMacroCallInfoAttrInfo {
        ProcMacroCallInfoAttrInfo {
            path,
            index,
            derive_index,
            resolved: None,
            expanded: false,
        }
    }

    pub fn proc_macro_kind(&self) -> RsProcMacroKind {
        if self.index == -1 {
            RsProcMacroKind::Derive
        } else {
            RsProcMacroKind::Attribute
        }
    }
}

impl fmt::Display for ProcMacroCallInfoAttrInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let path = self.path.join("::");
        if self.index == -1 {
            write!(f, "#[derive({path})]")
        } else {
            write!(f, "#[{path}]")
        }
    }
}

impl ProcMacroCallInfo {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        containing_mod: Arc<ModData>,
        macro_index: MacroIndex,
        attrs: Vec<ProcMacroCallInfoAttrInfo>,
        body: String,
        body_hash: Option<HashCode>,
        depth: i32,
        dollar_crate_map: DollarCrateMap,
        end_of_attrs_offset: i32,
        fixup_rust_syntax_errors: bool,
        original_item: Option<(VisItem, Namespaces, Option<RsProcMacroKind>)>,
        original_impls: Vec<SmolStr>,
    ) -> ProcMacroCallInfo {
        ProcMacroCallInfo {
            containing_mod,
            macro_index,
            attrs,
            body,
            body_hash,
            depth,
            dollar_crate_map,
            end_of_attrs_offset,
            fixup_rust_syntax_errors,
            original_item,
            original_impls,
            expanded_as_identity: false,
            attr_macro_failed: false,
            call_site: None,
        }
    }

    /// The call without its body, as recorded in [`CrateDefMap::proc_macro_calls`].
    pub(crate) fn without_body(&self) -> ProcMacroCallInfo {
        ProcMacroCallInfo {
            containing_mod: self.containing_mod.clone(),
            macro_index: self.macro_index.clone(),
            attrs: self.attrs.clone(),
            body: String::new(),
            body_hash: self.body_hash,
            depth: self.depth,
            dollar_crate_map: self.dollar_crate_map.clone(),
            end_of_attrs_offset: self.end_of_attrs_offset,
            fixup_rust_syntax_errors: self.fixup_rust_syntax_errors,
            original_item: self.original_item.clone(),
            original_impls: self.original_impls.clone(),
            expanded_as_identity: self.expanded_as_identity,
            attr_macro_failed: self.attr_macro_failed,
            call_site: self.call_site,
        }
    }

    /// Moves the call out, leaving it without its body.
    fn take(&mut self) -> ProcMacroCallInfo {
        ProcMacroCallInfo {
            body: std::mem::take(&mut self.body),
            ..self.without_body()
        }
    }

    /// The call with the body of `call`, the same call after a change of its body alone.
    pub(crate) fn with_body_of(&self, call: &ProcMacroCallLight) -> ProcMacroCallInfo {
        let call_site = self.call_site.map(|site| MacroCallSite {
            body_offset: u32::try_from(call.body_start_offset_in_expansion)
                .unwrap_or(site.body_offset),
            ..site
        });
        ProcMacroCallInfo {
            body: call.body.clone(),
            body_hash: call.body_hash,
            end_of_attrs_offset: call.end_of_attrs_offset,
            fixup_rust_syntax_errors: call.fixup_rust_syntax_errors,
            call_site,
            ..self.without_body()
        }
    }

    #[allow(clippy::wrong_self_convention)]
    pub fn into_macro_call_info(
        &self,
        db: &RoverDb,
        crate_: &CrateRef,
        attr: &ProcMacroCallInfoAttrInfo,
        derive_index: i32,
    ) -> Option<MacroCallInfo> {
        let MacroCallBodyWithHash { body, hash } = self.lower_body(db, crate_, attr.index)?;
        let macro_index = if attr.proc_macro_kind() == RsProcMacroKind::Attribute {
            self.macro_index.clone()
        } else {
            self.macro_index.append(derive_index)
        };
        Some(MacroCallInfo {
            containing_mod: self.containing_mod.clone(),
            macro_index,
            path: attr.path.clone(),
            body,
            body_hash: Some(hash),
            // Not used for proc macro calls.
            containing_file_id: None,
            depth: self.depth,
            dollar_crate_map: self.dollar_crate_map.clone(),
            call_site: self.call_site,
        })
    }

    fn lower_body(
        &self,
        db: &RoverDb,
        crate_: &CrateRef,
        attr_index: i32,
    ) -> Option<MacroCallBodyWithHash> {
        let end_of_attrs_offset = TextSize::new(u32::try_from(self.end_of_attrs_offset).ok()?);
        let body = match usize::try_from(attr_index) {
            Ok(attr_index) => do_prepare_attribute_proc_macro_call_body(
                db,
                &self.body,
                end_of_attrs_offset,
                crate_,
                attr_index,
                self.fixup_rust_syntax_errors,
            ),
            Err(_) => do_prepare_custom_derive_macro_call_body(
                db,
                &self.body,
                end_of_attrs_offset,
                crate_,
            ),
        }?;
        let hash = self.body_hash.unwrap_or_else(|| body.body_hash());
        Some(MacroCallBodyWithHash { body, hash })
    }
}

impl fmt::Display for ProcMacroCallInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let attrs: Vec<String> = self.attrs.iter().map(ToString::to_string).collect();
        write!(
            f,
            "{}:  {} {}",
            self.containing_mod.path,
            attrs.join(" "),
            self.body
        )
    }
}

#[derive(Debug, Clone)]
pub struct MacroCallInfo {
    pub containing_mod: Arc<ModData>,
    pub macro_index: MacroIndex,
    pub path: Vec<SmolStr>,
    pub body: MacroCallBody,
    /// `None` for `include!` macro.
    pub body_hash: Option<HashCode>,
    /// Needed only if this is an `include!` macro.
    pub containing_file_id: Option<FileId>,
    pub depth: i32,
    /// `src_offset` - [`CratePersistentId`];
    /// `dst_offset` - index of `MACRO_DOLLAR_CRATE_IDENTIFIER` in [`MacroCallInfo::body`].
    pub dollar_crate_map: DollarCrateMap,
    /// `None` if the call is in a macro expansion.
    pub call_site: Option<MacroCallSite>,
}

/// The location of a macro call outside macro expansions: the file and the offset of the call
/// body in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MacroCallSite {
    pub file_id: FileId,
    pub body_offset: u32,
}

impl fmt::Display for MacroCallInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}:  {}! {{ {:?} }}",
            self.containing_mod.path,
            self.path.join("::"),
            self.body
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MacroCallLightInfo {
    pub containing_mod: Arc<ModData>,
    pub macro_index: MacroIndex,
    pub kind: RsProcMacroKind,
}

pub(crate) type MacroData = (
    RsMacroDataWithHash<RsMacroData>,
    RsMacroCallDataWithHash,
    HashCode,
);

/// The definition and call data of a macro call in the crate of `def_map`, and their mix hash,
/// which identifies the expansion.
pub(crate) fn macro_data(
    db: &RoverDb,
    def_map: &CrateDefMap,
    crate_: &CrateRef,
    call: &MacroCallInfo,
    def: &MacroDefInfo,
) -> Option<MacroData> {
    let def_data = RsMacroDataWithHash::from_def_info(def, false).ok()?;
    let env = def_map.meta_data.env.clone();
    let call_data =
        RsMacroCallDataWithHash::new(RsMacroCallData::new(call.body.clone(), env), call.body_hash);
    let mix_hash = def_data.mix_hash_in_crate(db, &call_data, &**crate_)?;
    Some((def_data, call_data, mix_hash))
}

/// The file of `call` as seen by a procedural macro (`Span::local_file()`).
pub(crate) fn proc_macro_call_site(
    db: &RoverDb,
    call: &MacroCallInfo,
) -> Option<Arc<ProcMacroCallSite>> {
    let site = call.call_site?;
    let path = db.file_path(site.file_id)?.as_local()?.to_owned();
    let text = db.file_text(site.file_id)?;
    Some(Arc::new(ProcMacroCallSite {
        path,
        text,
        body_offset: site.body_offset,
    }))
}

/// The stub of the expansion of a macro call outside blocks.
pub(crate) fn build_expansion_stub(db: &RoverDb, text: &str) -> Option<Arc<StubTree>> {
    let file = RsPsiFactory::new().create_file(text);
    Some(Arc::new(RsStubBuilder::build(&file.syntax(db))))
}

/// "Invalid" means it belongs to a [`ModData`] which is no longer accessible from
/// `def_map.root` using [`ModData::child_modules`]. It could happen if there is a cfg-disabled
/// module, which we collect first (with its imports), and then a cfg-enabled module overrides
/// the previously created [`ModData`].
#[allow(clippy::mutable_key_type)]
fn remove_invalid_imports_and_macro_calls(def_map: &CrateDefMap, context: &mut CollectorContext) {
    if context.is_hanging_mode() {
        return;
    }
    let mut all_mods = FxHashSet::default();
    collect_child_mods(&def_map.root, &mut all_mods);
    context
        .imports
        .retain(|it| all_mods.contains(&it.containing_mod));
    context
        .macro_calls
        .retain(|it| all_mods.contains(it.containing_mod()));
}

#[allow(clippy::mutable_key_type)]
fn collect_child_mods(mod_: &Arc<ModData>, all_mods: &mut FxHashSet<Arc<ModData>>) {
    all_mods.insert(mod_.clone());
    let children: Vec<Arc<ModData>> = mod_.child_modules.read().values().cloned().collect();
    for child in &children {
        collect_child_mods(child, all_mods);
    }
}

/// This is a workaround for some real-project cases. See:
/// - `RsUseResolveTest::test_import_adds_same_name_as_existing`
/// - <https://github.com/rust-lang/cargo/blob/875e0123259b0b6299903fe4aea0a12ecde9324f/src/cargo/util/mod.rs#L23>
fn sort_imports(imports: &mut [Import]) {
    imports.sort_by_cached_key(|it| {
        (
            // cfg-enabled imports first
            matches!(it.visibility, Visibility::CfgDisabled),
            // named imports first
            it.is_glob,
            Reverse(
                it.containing_mod
                    .visible_items
                    .read()
                    .contains_key(&it.name_in_scope),
            ),
            // imports from nested modules first
            Reverse(it.containing_mod.path.segments.len()),
        )
    });
}

/// A faster alternative to `retain` that doesn't preserve element order. `filter` is allowed to
/// append to `list`. Returns `true` if any elements were removed.
fn in_place_remove_if<T>(
    list: &mut Vec<T>,
    mut filter: impl FnMut(&mut Vec<T>, usize) -> bool,
) -> bool {
    let mut removed = false;
    let mut index = 0;
    while index < list.len() {
        if filter(list, index) {
            removed = true;
            list.swap_remove(index);
        } else {
            index += 1;
        }
    }
    removed
}

/// Splits the macro calls to expand in parallel. The calls of each procedural macro library
/// form a batch of their own, sorted in the source order: the proc macro server expands them
/// one by one in the same process (see `ProcMacroServerPool`), so that procedural macros
/// that keep state between invocations see them in the order the compiler does.
fn split_in_ordered_batches(macros: Vec<ExpansionInput>) -> Vec<Vec<ExpansionInput>> {
    let mut proc_macro_batches: IndexMap<std::path::PathBuf, Vec<ExpansionInput>> =
        IndexMap::default();
    let mut other = Vec::new();
    for input in macros {
        let lib = match &input.def {
            MacroDefInfo::Proc(def) => def.proc_macro_artifact.as_ref().map(|it| it.path.clone()),
            _ => None,
        };
        match lib {
            Some(lib) => proc_macro_batches.entry(lib).or_default().push(input),
            None => other.push(input),
        }
    }
    let mut batches = if other.is_empty() {
        Vec::new()
    } else {
        split_in_batches(other, 100)
    };
    for (_, mut batch) in proc_macro_batches {
        batch.sort_by(|a, b| a.call.macro_index.cmp(&b.call.macro_index));
        batches.push(batch);
    }
    batches
}

fn split_in_batches<T>(list: Vec<T>, batch_size: usize) -> Vec<Vec<T>> {
    if list.len() <= batch_size {
        return vec![list];
    }
    let number_batches = list.len().div_ceil(batch_size);
    let adjusted_batch_size = list.len().div_ceil(number_batches);
    let mut batches = Vec::with_capacity(number_batches);
    let mut iter = list.into_iter().peekable();
    while iter.peek().is_some() {
        batches.push(iter.by_ref().take(adjusted_batch_size).collect());
    }
    batches
}

pub fn push_resolution_from_import(mod_data: &ModData, name: &str, def: PerNs) -> bool {
    debug_assert!(!def.is_empty());

    // Optimization: fast path.
    let def_existing = {
        let mut visible_items = mod_data.visible_items.write();
        match visible_items.get(name) {
            Some(def_existing) => def_existing,
            None => {
                visible_items.put(SmolStr::new(name), def);
                return true;
            }
        }
    };

    merge_resolution_from_import(mod_data, name, def, def_existing)
}

fn merge_resolution_from_import(
    mod_data: &ModData,
    name: &str,
    def: PerNs,
    def_existing: PerNs,
) -> bool {
    let types_new = merge_resolution_one_ns(&def.types, &def_existing.types);
    let values_new = merge_resolution_one_ns(&def.values, &def_existing.values);
    let macros_new = merge_resolution_one_ns(&def.macros, &def_existing.macros);
    if def_existing.types == types_new
        && def_existing.values == values_new
        && def_existing.macros == macros_new
    {
        return false;
    }
    mod_data.visible_items.write().put(
        SmolStr::new(name),
        PerNs::new(types_new, values_new, macros_new),
    );
    true
}

fn merge_resolution_one_ns(vis_items: &[VisItem], vis_items_existing: &[VisItem]) -> Vec<VisItem> {
    if vis_items.is_empty() {
        return vis_items_existing.to_vec();
    }
    if vis_items_existing.is_empty() {
        return vis_items.to_vec();
    }

    // All existing items must have the same visibility type.
    let visibility_type = vis_items.visibility_type();
    let visibility_type_existing = vis_items_existing.visibility_type();
    if visibility_type.is_wider(visibility_type_existing) {
        return vis_items.to_vec();
    }
    if visibility_type_existing.is_wider(visibility_type) {
        return vis_items_existing.to_vec();
    }

    // All existing items must have the same import type.
    match (import_type(vis_items), import_type(vis_items_existing)) {
        (ImportType::Glob, ImportType::Named) => return vis_items_existing.to_vec(),
        (ImportType::Named, ImportType::Glob) => return vis_items.to_vec(),
        _ => {}
    }

    // For performance reasons.
    if visibility_type_existing == VisibilityType::CfgDisabled
        && visibility_type == VisibilityType::CfgDisabled
    {
        return vis_items.to_vec();
    }

    // Actual multiresolve: unite items, and if there are two same items (same path), choose the
    // widest visibility.
    merge_resolution_one_ns_multiresolve(vis_items, vis_items_existing)
}

fn merge_resolution_one_ns_multiresolve(
    vis_items: &[VisItem],
    vis_items_existing: &[VisItem],
) -> Vec<VisItem> {
    let mut result: IndexMap<&ModPath, &VisItem> =
        vis_items_existing.iter().map(|it| (&it.path, it)).collect();
    for vis_item in vis_items {
        match result.get_mut(&vis_item.path) {
            None => {
                result.insert(&vis_item.path, vis_item);
            }
            Some(vis_item_existing) => {
                if vis_item
                    .visibility
                    .is_strictly_more_permissive(&vis_item_existing.visibility)
                {
                    *vis_item_existing = vis_item;
                }
            }
        }
    }
    result.into_values().cloned().collect()
}

pub trait DefCollectorVisItemsExt {
    /// All items must have the same visibility type.
    fn visibility_type(&self) -> VisibilityType;
}

impl DefCollectorVisItemsExt for [VisItem] {
    fn visibility_type(&self) -> VisibilityType {
        let visibility_type = self[0].visibility.type_();
        debug_assert!(
            self.iter()
                .all(|it| it.visibility.type_() == visibility_type)
        );
        visibility_type
    }
}

/// All items must have the same import type.
fn import_type(vis_items: &[VisItem]) -> ImportType {
    let is_from_named_import = vis_items[0].is_from_named_import;
    debug_assert!(
        vis_items
            .iter()
            .all(|it| it.is_from_named_import == is_from_named_import)
    );
    if is_from_named_import {
        ImportType::Named
    } else {
        ImportType::Glob
    }
}

impl CrateDefMap {
    fn after_built(&self) {
        self.root
            .visit_descendants(&mut |it| it.set_is_shadowed_by_other_file(false));
        self.compact();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn in_place_remove_if_processes_appended_elements() {
        let mut list = vec![1, 2, 3, 4];
        let removed = in_place_remove_if(&mut list, |list, index| {
            let value = list[index];
            if value == 2 {
                list.push(10);
            }
            value % 2 == 0
        });
        assert!(removed);
        list.sort();
        assert_eq!(list, vec![1, 3]);
    }

    #[test]
    fn in_place_remove_if_without_removals() {
        let mut list = vec![1, 3, 5];
        assert!(!in_place_remove_if(&mut list, |list, index| list[index]
            % 2
            == 0));
        assert_eq!(list, vec![1, 3, 5]);
    }

    #[test]
    fn split_in_batches_balances_batch_sizes() {
        assert_eq!(split_in_batches(vec![1, 2, 3], 5), vec![vec![1, 2, 3]]);
        let batches = split_in_batches((0..201).collect::<Vec<_>>(), 100);
        let sizes: Vec<usize> = batches.iter().map(Vec::len).collect();
        assert_eq!(sizes, vec![67, 67, 67]);
        assert_eq!(
            batches.into_iter().flatten().collect::<Vec<_>>(),
            (0..201).collect::<Vec<_>>()
        );
    }
}
