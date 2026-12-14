//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve2/ModCollector.kt

use std::sync::Arc;

use rover_base::cancel::check_canceled_current;
use rover_base::constants::MOD_RS_FILE;
use rover_base::ids::StubId;
use rover_base::openapiext::utils::UtilsVirtualFileExt;
use rover_db::RoverDb;
use rover_db::stubs::StubTree;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::ptr::SyntaxNodePtr;
use rustc_hash::FxHashMap;
use smol_str::SmolStr;

use crate::crate_::CrateRef;
use crate::macros::MacroCallBody;
use crate::psi::element::{FromPsiNode, PsiElement, PsiNode, RsFileNode};
use crate::psi::ext::{
    AnyRsItemsOwner, RsDocAndAttributeOwnerExt, RsDocAndAttributeOwnerRsStubNodeExt,
    RsEnumItemRsStubNodeExt,
};
use crate::psi::rs_code_fragment::RsCodeFragment;
use crate::psi::rs_file::{RsFile, RsFileBase};
use crate::resolve::namespace::ENUM_VARIANT_NS;
use crate::resolve2::crate_def_map::{
    CrateDefMap, FileId, MacroIndex, ModData, PerNs, RESOLVE_LOG, VisItem, Visibility,
};
use crate::resolve2::def_collector::{
    DeclMacro2DefInfo, DeclMacroDefInfo, Import, MacroCallInfo, MacroCallInfoBase, MacroCallSite,
    MacroDefInfo, ProcMacroCallInfo, ProcMacroCallInfoAttrInfo,
};
use crate::resolve2::facade_build_def_map::CollectorContext;
use crate::resolve2::file_modification_tracker::HashCalculator;
use crate::resolve2::mod_collector_base::{
    CompositeModVisitor, ImplLight, ImportLight, ItemLight, Macro2DefLight, MacroCallLight,
    MacroDefLight, ModCollectorBase, ModOrEnumItemLight, ModVisitor, ProcMacroCallLight,
    SimpleItemLight, VisibilityLight,
};
use crate::resolve2::util::{DollarCrateHelper, DollarCrateMap, RsBlockStubBuilderExt};
use crate::stubs::stub_builder::RsStubBuilder;
use crate::stubs::stub_implementations::{RsStubNode, RsStubPayload};
use crate::utils::evaluation::ThreeValuedLogic;

/// Called when a new item is found. Returns `true` if [`ModData::visible_items`] were changed.
pub type OnAddItem<'a> = dyn Fn(&Arc<ModData>, &str, PerNs, &Visibility) -> bool + 'a;

pub struct ModCollectorContext<'a> {
    pub def_map: &'a CrateDefMap,
    pub context: &'a mut CollectorContext,
    pub macro_depth: i32,
    /// Called when a new `RsItemElement` is found.
    ///
    /// Default behaviour: just add it to [`ModData::visible_items`]. Behaviour when processing
    /// expanded items: add it to [`ModData::visible_items`] and propagate to modules which have
    /// a glob import from the [`ModData`].
    pub on_add_item: Box<OnAddItem<'a>>,
}

impl<'a> ModCollectorContext<'a> {
    pub fn new(
        def_map: &'a CrateDefMap,
        context: &'a mut CollectorContext,
    ) -> ModCollectorContext<'a> {
        ModCollectorContext::new_with_on_add_item(
            def_map,
            context,
            0,
            Box::new(|containing_mod, name, per_ns, _| {
                containing_mod.add_visible_item(name, per_ns)
            }),
        )
    }

    pub fn new_with_on_add_item(
        def_map: &'a CrateDefMap,
        context: &'a mut CollectorContext,
        macro_depth: i32,
        on_add_item: Box<OnAddItem<'a>>,
    ) -> ModCollectorContext<'a> {
        ModCollectorContext {
            def_map,
            context,
            macro_depth,
            on_add_item,
        }
    }

    pub fn is_hanging_mode(&self) -> bool {
        self.context.is_hanging_mode()
    }
}

pub type LegacyMacros = FxHashMap<SmolStr, Arc<DeclMacroDefInfo>>;

#[allow(clippy::too_many_arguments)]
pub fn collect_scope(
    db: &RoverDb,
    scope: &AnyRsItemsOwner,
    mod_data: &Arc<ModData>,
    context: &mut ModCollectorContext<'_>,
    mod_macro_index: MacroIndex,
    dollar_crate_helper: Option<&DollarCrateHelper>,
    include_macro_index: Option<MacroIndex>,
    propagate_legacy_macros: bool,
) -> LegacyMacros {
    let hash_calculator = mod_data
        .is_normal_crate
        .then(|| HashCalculator::new(mod_data.is_enabled_by_cfg_inner));

    let scope_file = match scope {
        AnyRsItemsOwner::File(file) => file_of_items_owner(file),
        _ => None,
    };
    let include_macro_file = if include_macro_index.is_some() {
        let file_id = scope_file.as_ref().and_then(RsFile::file_id);
        if file_id.is_none() {
            tracing::error!(target: RESOLVE_LOG, "An `include!`-ed scope must be a physical file");
        }
        file_id
    } else {
        None
    };

    let Some((tree, stub_id)) = get_or_build_stub(db, scope) else {
        return LegacyMacros::default();
    };
    let Some(stub) = RsStubNode::new(&tree, stub_id) else {
        return LegacyMacros::default();
    };
    let legacy_macros = {
        let mut collector = ModCollector::new(
            db,
            mod_data.clone(),
            context,
            mod_macro_index,
            hash_calculator.as_ref(),
            dollar_crate_helper,
            include_macro_file,
        );
        collector.collect_mod(stub, propagate_legacy_macros);
        collector.legacy_macros
    };

    if let (Some(hash_calculator), Some(file)) = (&hash_calculator, &scope_file) {
        context.def_map.add_visited_file(
            db,
            file,
            mod_data,
            hash_calculator.get_file_hash(),
            hash_calculator.get_file_structure_hash(),
            include_macro_index,
        );
    }

    legacy_macros
}

pub fn collect_expanded_elements(
    db: &RoverDb,
    scope: RsStubNode<'_>,
    call: &MacroCallInfo,
    context: &mut ModCollectorContext<'_>,
    dollar_crate_helper: Option<&DollarCrateHelper>,
) {
    let mut collector = ModCollector::new(
        db,
        call.containing_mod.clone(),
        context,
        call.macro_index.clone(),
        None,
        dollar_crate_helper,
        None,
    );
    collector.collect_mod(scope, true);
}

/// Collects explicitly declared items in all modules of a crate. Also populates
/// [`CollectorContext::imports`] and [`CollectorContext::macro_calls`].
struct ModCollector<'a, 'c> {
    db: &'a RoverDb,
    mod_data: Arc<ModData>,
    context: &'a mut ModCollectorContext<'c>,
    /// When collecting explicit items in `mod_data` - equal to `mod_data.macro_index`. When
    /// collecting expanded items - equal to the macro index of the macro call.
    parent_macro_index: MacroIndex,
    hash_calculator: Option<&'a HashCalculator>,
    dollar_crate_helper: Option<&'a DollarCrateHelper>,
    /// The containing file, if it is `include!`-ed.
    include_macro_file: Option<FileId>,

    /// Stores collected legacy macros, as well as macros from collected mods with `macro_use`
    /// attribute. Will be propagated to (lexically) succeeding modules. See
    /// `propagate_legacy_macros`.
    legacy_macros: LegacyMacros,
}

impl<'a, 'c> ModCollector<'a, 'c> {
    fn new(
        db: &'a RoverDb,
        mod_data: Arc<ModData>,
        context: &'a mut ModCollectorContext<'c>,
        parent_macro_index: MacroIndex,
        hash_calculator: Option<&'a HashCalculator>,
        dollar_crate_helper: Option<&'a DollarCrateHelper>,
        include_macro_file: Option<FileId>,
    ) -> ModCollector<'a, 'c> {
        ModCollector {
            db,
            mod_data,
            context,
            parent_macro_index,
            hash_calculator,
            dollar_crate_helper,
            include_macro_file,
            legacy_macros: FxHashMap::default(),
        }
    }

    fn crate_(&self) -> CrateRef {
        self.context.context.crate_.clone()
    }

    fn collect_mod(&mut self, mod_: RsStubNode<'_>, propagate_legacy_macros: bool) {
        let db = self.db;
        let crate_ = self.crate_();
        let is_deeply_enabled_by_cfg = self.mod_data.is_deeply_enabled_by_cfg();
        match self.hash_calculator {
            Some(hash_calculator) => {
                let stdlib_attributes = (self.mod_data.is_normal_crate
                    && self.mod_data.is_crate_root())
                .then_some(self.context.def_map.stdlib_attributes);
                let file_relative_path = self.mod_data.file_relative_path.clone();
                let mut hash_visitor = hash_calculator.get_visitor(
                    db,
                    &crate_,
                    &file_relative_path,
                    stdlib_attributes,
                );
                let mut visitor = CompositeModVisitor::new(&mut hash_visitor, self);
                ModCollectorBase::collect_mod(
                    db,
                    mod_,
                    is_deeply_enabled_by_cfg,
                    &mut visitor,
                    &crate_,
                );
            }
            None => {
                ModCollectorBase::collect_mod(db, mod_, is_deeply_enabled_by_cfg, self, &crate_)
            }
        }
        if propagate_legacy_macros {
            let mod_data = self.mod_data.clone();
            self.propagate_legacy_macros(&mod_data);
        }
    }

    /// Whether `stub` (an item of [`ModCollector::mod_data`]) exists only when `cfg(test)` is
    /// enabled in a non-workspace crate. See [`ModData::is_cfg_test_only`].
    fn is_cfg_test_only(&self, stub: RsStubNode<'_>) -> bool {
        self.mod_data.is_cfg_test_only
            || self
                .context
                .context
                .non_test_cfg_evaluator()
                .is_some_and(|evaluator| {
                    stub.evaluate_cfg_lazy_cfg_evaluator(self.db, evaluator)
                        == ThreeValuedLogic::False
                })
    }

    /// Collects the item and the impls under an attribute macro which is not expanded, as if
    /// the macro were an identity one. See also `DefCollector::treat_as_identity_macro`.
    fn collect_proc_macro_call_as_identity(&mut self, call: &ProcMacroCallLight) {
        if let Some(item) = &call.original_item {
            self.collect_simple_item(item);
        }
        for impl_ in &call.original_impls {
            self.collect_impl(impl_);
        }
    }

    /// The location of a macro call whose body starts at `body_offset` in the collected scope,
    /// if the scope is a file (or a module in a file) rather than a macro expansion.
    fn call_site(&self, body_offset: i32) -> Option<MacroCallSite> {
        if self.dollar_crate_helper.is_some() || self.mod_data.is_block {
            return None;
        }
        let file_id = match self.include_macro_file {
            Some(file_id) => file_id,
            None if self.context.macro_depth == 0 => self.mod_data.file_id?,
            None => return None,
        };
        Some(MacroCallSite {
            file_id,
            body_offset: u32::try_from(body_offset).ok()?,
        })
    }

    /// Impls of hanging modules and blocks are not part of the crate.
    fn records_impls(&self) -> bool {
        !self.mod_data.is_block && !self.context.is_hanging_mode()
    }

    fn add_item(
        &self,
        containing_mod: &Arc<ModData>,
        name: &str,
        per_ns: PerNs,
        visibility: &Visibility,
    ) -> bool {
        (self.context.on_add_item)(containing_mod, name, per_ns, visibility)
    }

    fn convert_to_vis_item(
        &self,
        item: &dyn ItemLight,
        is_mod_or_enum: bool,
        is_trait: bool,
        force_cfg_disabled_visibility: bool,
    ) -> VisItem {
        let visibility = if force_cfg_disabled_visibility {
            Visibility::CfgDisabled
        } else {
            self.convert_visibility(item.visibility(), item.is_deeply_enabled_by_cfg())
        };
        let item_path = self.mod_data.path.append(item.name().clone());
        VisItem::new(item_path, visibility, is_mod_or_enum, is_trait, true)
    }

    fn try_collect_child_module(
        &mut self,
        item: &ModOrEnumItemLight,
        stub: RsStubNode<'_>,
        index: i32,
    ) -> Option<Arc<ModData>> {
        if stub.kind() == SyntaxKind::ENUM_ITEM {
            return Some(self.collect_enum_as_mod_data(item, stub));
        }

        let db = self.db;
        let crate_ = self.crate_();
        let parent_owned_directory = self
            .include_macro_file
            .and_then(|file| parent_directory(db, file))
            .or_else(|| self.mod_data.get_owned_directory(db));
        let child_mod = match stub.kind() {
            SyntaxKind::MOD_ITEM => ChildMod {
                name: item.name.clone(),
                has_macro_use: item.has_macro_use,
                kind: ChildModKind::Inline { mod_: stub },
            },
            SyntaxKind::MOD_DECL_ITEM => {
                let child_mod_psi = self.resolve_mod_decl(
                    &item.name,
                    item.path_attribute.as_deref(),
                    parent_owned_directory,
                )?;
                let has_macro_use =
                    item.has_macro_use || has_macro_use_inner(db, &child_mod_psi, &crate_);
                ChildMod {
                    name: item.name.clone(),
                    has_macro_use,
                    kind: ChildModKind::File {
                        file: child_mod_psi,
                    },
                }
            }
            _ => return None,
        };

        let is_deeply_enabled_by_cfg_outer = item.is_deeply_enabled_by_cfg;
        let is_enabled_by_cfg_inner = match &child_mod.kind {
            ChildModKind::File { file } => {
                file.psi_node().is_enabled_by_cfg_self(db, Some(&crate_))
            }
            ChildModKind::Inline { .. } => true,
        };
        let is_cfg_test_only = self.is_cfg_test_only(stub)
            || match (
                &child_mod.kind,
                self.context.context.non_test_cfg_evaluator(),
            ) {
                (ChildModKind::File { file }, Some(evaluator)) => {
                    file.psi_node()
                        .evaluate_cfg_lazy_cfg_evaluator(db, evaluator)
                        == ThreeValuedLogic::False
                }
                _ => false,
            };
        let (child_mod_data, child_mod_legacy_macros) = self.collect_child_module(
            &child_mod,
            is_deeply_enabled_by_cfg_outer,
            is_enabled_by_cfg_inner,
            is_cfg_test_only,
            item.path_attribute.as_deref(),
            index,
            parent_owned_directory,
        );
        if child_mod.has_macro_use && child_mod_data.is_deeply_enabled_by_cfg() {
            self.mod_data.add_legacy_macros(&child_mod_legacy_macros);
            self.legacy_macros.extend(child_mod_legacy_macros);
        }
        if child_mod_data.is_rs_file()
            && child_mod_data.has_path_attribute_relative_to_parent_file()
            && let Some(file_id) = child_mod_data.file_id
        {
            record_child_file_in_unusual_location(db, &self.mod_data, file_id);
        }
        Some(child_mod_data)
    }

    #[allow(clippy::too_many_arguments)]
    fn collect_child_module(
        &mut self,
        child_mod: &ChildMod<'_>,
        is_deeply_enabled_by_cfg_outer: bool,
        is_enabled_by_cfg_inner: bool,
        is_cfg_test_only: bool,
        path_attribute: Option<&str>,
        index: i32,
        parent_owned_directory: Option<FileId>,
    ) -> (Arc<ModData>, LegacyMacros) {
        check_canceled_current();
        let db = self.db;
        let child_mod_path = self.mod_data.path.append(child_mod.name.clone());
        let (file_id, file_relative_path) = match &child_mod.kind {
            ChildModKind::File { file } => (file.file_id(), String::new()),
            ChildModKind::Inline { .. } => (
                self.mod_data.file_id,
                format!("{}::{}", self.mod_data.file_relative_path, child_mod.name),
            ),
        };
        let owned_directory_id = child_mod.get_owned_directory(
            db,
            &self.mod_data,
            parent_owned_directory,
            path_attribute,
        );
        let child_mod_data = ModData::new(
            Some(&self.mod_data),
            self.mod_data.crate_,
            child_mod_path,
            self.parent_macro_index.append(index),
            is_deeply_enabled_by_cfg_outer,
            is_enabled_by_cfg_inner,
            is_cfg_test_only,
            file_id,
            file_relative_path,
            owned_directory_id,
            path_attribute.is_some(),
            child_mod.has_macro_use,
            false,
            true,
            None,
            false,
            self.context.def_map.crate_description.clone(),
        );
        {
            let parent_legacy_macros = self.mod_data.legacy_macros.read();
            let mut child_legacy_macros = child_mod_data.legacy_macros.write();
            for (name, defs) in parent_legacy_macros.entries() {
                child_legacy_macros.put(name.clone(), defs.to_vec());
            }
        }

        let child_mod_legacy_macros = match &child_mod.kind {
            ChildModKind::Inline { mod_ } => {
                let mut collector = ModCollector::new(
                    db,
                    child_mod_data.clone(),
                    &mut *self.context,
                    child_mod_data.macro_index.clone(),
                    self.hash_calculator,
                    self.dollar_crate_helper,
                    self.include_macro_file,
                );
                collector.collect_mod(*mod_, false);
                collector.legacy_macros
            }
            ChildModKind::File { file } => collect_scope(
                db,
                &AnyRsItemsOwner::File(file.psi_node().clone()),
                &child_mod_data,
                self.context,
                child_mod_data.macro_index.clone(),
                None,
                None,
                false,
            ),
        };
        (child_mod_data, child_mod_legacy_macros)
    }

    fn collect_enum_as_mod_data(
        &mut self,
        enum_: &ModOrEnumItemLight,
        enum_stub: RsStubNode<'_>,
    ) -> Arc<ModData> {
        let db = self.db;
        let crate_ = self.crate_();
        let enum_name = &enum_.name;
        let enum_path = self.mod_data.path.append(enum_name.clone());
        let enum_data = ModData::new(
            Some(&self.mod_data),
            self.mod_data.crate_,
            enum_path.clone(),
            // Not used anyway
            MacroIndex::new(Vec::new()),
            enum_.is_deeply_enabled_by_cfg,
            true,
            self.mod_data.is_cfg_test_only,
            self.mod_data.file_id,
            format!("{}::{enum_name}", self.mod_data.file_relative_path),
            // Actually can use any value here
            self.mod_data.owned_directory_id,
            self.mod_data.has_path_attribute,
            false,
            true,
            true,
            None,
            false,
            self.context.def_map.crate_description.clone(),
        );
        for variant in enum_stub.variants() {
            let Some(variant_name) = variant.name() else {
                continue;
            };
            let variant_path = enum_path.append(SmolStr::new(variant_name));
            let is_variant_deeply_enabled_by_cfg =
                enum_data.is_deeply_enabled_by_cfg() && variant.is_enabled_by_cfg_self(db, &crate_);
            let variant_visibility = if is_variant_deeply_enabled_by_cfg {
                Visibility::Public
            } else {
                Visibility::CfgDisabled
            };
            let variant = VisItem::new(variant_path, variant_visibility, false, false, true);
            enum_data.add_visible_item(variant_name, PerNs::from(variant, ENUM_VARIANT_NS));
        }
        enum_data
    }

    /// Propagates macro defs expanded from `foo!()` to `mod2`:
    /// ```text
    /// mod mod1;
    /// foo!();
    /// mod mod2;
    /// ```
    fn propagate_legacy_macros(&self, mod_data: &Arc<ModData>) {
        if self.legacy_macros.is_empty() {
            return;
        }
        let child_modules: Vec<Arc<ModData>> =
            mod_data.child_modules.read().values().cloned().collect();
        for child_mod in child_modules {
            if !child_mod.is_enum
                && MacroIndex::should_propagate(&self.parent_macro_index, &child_mod.macro_index)
            {
                child_mod.visit_descendants(&mut |it| it.add_legacy_macros(&self.legacy_macros));
            }
        }
        if mod_data.has_macro_use {
            let Some(parent) = mod_data.parent() else {
                return;
            };
            parent.add_legacy_macros(&self.legacy_macros);
            self.propagate_legacy_macros(&parent);
        }
    }

    fn convert_visibility(
        &self,
        visibility: &VisibilityLight,
        is_deeply_enabled_by_cfg: bool,
    ) -> Visibility {
        if !is_deeply_enabled_by_cfg {
            return Visibility::CfgDisabled;
        }
        match visibility {
            VisibilityLight::Public => Visibility::Public,
            VisibilityLight::RestrictedCrate => self.context.def_map.root.visibility_in_self(),
            VisibilityLight::Private => self.mod_data.visibility_in_self(),
            VisibilityLight::Restricted { in_path } => {
                resolve_restricted_visibility(in_path, &self.mod_data)
                    .unwrap_or_else(|| self.context.def_map.root.visibility_in_self())
            }
        }
    }

    /// See also `process_mod_decl_resolve_variants`.
    fn resolve_mod_decl(
        &mut self,
        name: &str,
        path_attribute: Option<&str>,
        parent_owned_directory: Option<FileId>,
    ) -> Option<RsFile> {
        let db = self.db;
        let (parent_directory, file_names) = match path_attribute {
            None => (
                parent_owned_directory?,
                vec![format!("{name}.rs"), format!("{name}/{MOD_RS_FILE}")],
            ),
            Some(path_attribute) => {
                // https://doc.rust-lang.org/reference/items/modules.html#the-path-attribute
                let parent_directory = if self.mod_data.is_rs_file() {
                    // For path attributes on modules not inside inline module blocks, the file
                    // path is relative to the directory the source file is located.
                    let containing_file = self.mod_data.as_virtual_file(db)?;
                    parent_directory(db, containing_file)
                } else {
                    // Paths for path attributes inside inline module blocks are relative to the
                    // directory of file including the inline module components as directories.
                    parent_owned_directory
                }?;
                (
                    parent_directory,
                    vec![to_system_independent_name(path_attribute)],
                )
            }
        };

        let virtual_files: Vec<FileId> = file_names
            .iter()
            .filter_map(|file_name| {
                find_file_by_maybe_relative_path(db, parent_directory, file_name)
            })
            .collect();
        // Note: It is possible that `virtual_files` is not empty, but the result is `None`, when
        // e.g. the file is not a Rust file
        if virtual_files.is_empty()
            && !self.context.is_hanging_mode()
            && let Some(parent_directory_path) = db.file_path(parent_directory)
        {
            let mut missed_files = self.context.def_map.missed_files.write();
            for file_name in &file_names {
                missed_files.push(parent_directory_path.join(file_name));
            }
        }
        match virtual_files.as_slice() {
            [file_id] => RsFile::from_file_id(db, *file_id),
            _ => None,
        }
    }
}

impl ModVisitor for ModCollector<'_, '_> {
    fn collect_simple_item(&mut self, item: &SimpleItemLight) {
        let name = &item.name;

        let vis_item = self.convert_to_vis_item(item, false, item.is_trait, false);
        let visibility = vis_item.visibility.clone();
        let per_ns = PerNs::from(vis_item, item.namespaces);
        self.add_item(&self.mod_data, name, per_ns, &visibility);

        // See also `DefCollector::treat_as_identity_macro`
        if let Some(proc_macro_kind) = item.proc_macro_kind {
            self.mod_data
                .proc_macros
                .write()
                .insert(name.clone(), proc_macro_kind);
        }
    }

    fn collect_mod_or_enum_item(&mut self, item: &ModOrEnumItemLight, stub: RsStubNode<'_>) {
        let name = &item.name;

        // Could be `None` if `resolve()` on `RsModDeclItem` returns `None`
        let child_mod_data = self.try_collect_child_module(item, stub, item.macro_index_in_parent);

        let force_cfg_disabled_visibility = child_mod_data
            .as_ref()
            .is_some_and(|it| !it.is_enabled_by_cfg_inner);
        let vis_item = self.convert_to_vis_item(item, true, false, force_cfg_disabled_visibility);
        let Some(child_mod_data) = child_mod_data else {
            return;
        };
        child_mod_data.set_as_vis_item(vis_item.clone());
        let visibility = vis_item.visibility.clone();
        let per_ns = PerNs::types(vis_item);
        let changed = self.add_item(&self.mod_data, name, per_ns, &visibility);

        // We have to check `changed` to be sure that `child_modules` and `visible_items` are
        // consistent. Note that here we choose the first mod if there are multiple mods with the
        // same visibility (e.g. CfgDisabled).
        if changed {
            self.mod_data
                .child_modules
                .write()
                .insert(name.clone(), child_mod_data);
        }
    }

    fn collect_import(&mut self, import: &ImportLight) {
        let use_path = match self.dollar_crate_helper {
            Some(helper) if !import.is_extern_crate => {
                helper.convert_path(&import.use_path, import.offset_in_expansion)
            }
            _ => import.use_path.clone(),
        };
        let visibility =
            self.convert_visibility(&import.visibility, import.is_deeply_enabled_by_cfg);
        self.context.context.imports.push(Import::new(
            self.mod_data.clone(),
            use_path,
            import.name_in_scope.clone(),
            visibility,
            import.is_glob,
            import.is_extern_crate,
            import.is_prelude,
        ));

        if import.is_deeply_enabled_by_cfg
            && import.is_extern_crate
            && import.is_macro_use
            && !self.context.is_hanging_mode()
        {
            match import.use_path.as_slice() {
                [extern_crate_name] => self
                    .context
                    .def_map
                    .import_extern_crate_macros(extern_crate_name),
                path => tracing::error!(
                    target: RESOLVE_LOG,
                    "`extern crate` path must have a single segment: {path:?}"
                ),
            }
        }
    }

    fn collect_macro_call(&mut self, call: &MacroCallLight, stub: RsStubNode<'_>) {
        debug_assert!(
            self.mod_data.is_deeply_enabled_by_cfg(),
            "for performance reasons cfg-disabled macros should not be collected"
        );
        if self.is_cfg_test_only(stub) {
            return;
        }
        let body_hash = call.body_hash;
        if body_hash.is_none() && call.path.last().map(SmolStr::as_str) != Some("include") {
            return;
        }
        let path = match self.dollar_crate_helper {
            Some(helper) => helper.convert_path(&call.path, call.path_offset_in_expansion),
            None => call.path.clone(),
        };
        let dollar_crate_map = self
            .dollar_crate_helper
            .map(|helper| {
                helper.get_dollar_crate_map(
                    call.body_start_offset_in_expansion,
                    call.body_end_offset_in_expansion,
                )
            })
            .unwrap_or_else(DollarCrateMap::empty);
        let macro_index = self.parent_macro_index.append(call.macro_index_in_parent);
        let info = MacroCallInfo {
            containing_mod: self.mod_data.clone(),
            macro_index,
            path,
            body: MacroCallBody::FunctionLike {
                text: call.body.clone(),
            },
            body_hash,
            containing_file_id: self.include_macro_file.or(self.mod_data.file_id),
            depth: self.context.macro_depth,
            dollar_crate_map,
            call_site: self.call_site(call.body_start_offset_in_expansion),
        };
        self.context
            .context
            .macro_calls
            .push(MacroCallInfoBase::Macro(info));
    }

    fn collect_proc_macro_call(&mut self, call: &ProcMacroCallLight, stub: RsStubNode<'_>) {
        debug_assert!(
            self.mod_data.is_deeply_enabled_by_cfg(),
            "for performance reasons cfg-disabled macros should not be collected"
        );
        if self.is_cfg_test_only(stub) {
            self.collect_proc_macro_call_as_identity(call);
            return;
        }
        let macro_index = self.parent_macro_index.append(call.macro_index_in_parent);
        let mut derive_index_counter = -1;
        let attrs = call
            .attrs
            .iter()
            .map(|attr| {
                let path = match self.dollar_crate_helper {
                    Some(helper) => {
                        helper.convert_path(&attr.path, attr.path_start_offset_in_expansion)
                    }
                    None => attr.path.clone(),
                };
                let derive_index = if attr.index == -1 {
                    derive_index_counter += 1;
                    derive_index_counter
                } else {
                    -1
                };
                ProcMacroCallInfoAttrInfo::new(path, attr.index, derive_index)
            })
            .collect();
        let dollar_crate_map = self
            .dollar_crate_helper
            .map(|helper| {
                helper.get_dollar_crate_map(
                    call.body_start_offset_in_expansion,
                    call.body_end_offset_in_expansion,
                )
            })
            .unwrap_or_else(DollarCrateMap::empty);
        let original_item = call.original_item.as_ref().map(|item| {
            let vis_item = self.convert_to_vis_item(item, false, item.is_trait, false);
            (vis_item, item.namespaces, item.proc_macro_kind)
        });
        let original_impls = if self.records_impls() {
            call.original_impls
                .iter()
                .filter(|it| it.is_deeply_enabled_by_cfg)
                .flat_map(|it| it.fingerprints.iter().cloned())
                .collect()
        } else {
            Vec::new()
        };
        let mut info = ProcMacroCallInfo::new(
            self.mod_data.clone(),
            macro_index,
            attrs,
            call.body.clone(),
            call.body_hash,
            self.context.macro_depth,
            dollar_crate_map,
            call.end_of_attrs_offset,
            call.fixup_rust_syntax_errors,
            original_item,
            original_impls,
        );
        info.call_site = self.call_site(call.body_start_offset_in_expansion);
        self.context
            .context
            .macro_calls
            .push(MacroCallInfoBase::ProcMacro(info));
    }

    fn collect_macro_def(&mut self, def: &MacroDefLight) {
        let Some(body_hash) = def.body_hash else {
            return;
        };
        let macro_path = self.mod_data.path.append(def.name.clone());
        let macro_index = self.parent_macro_index.append(def.macro_index_in_parent);

        let def_info = Arc::new(DeclMacroDefInfo::new(
            self.mod_data.crate_,
            macro_path.clone(),
            macro_index,
            def.body.clone(),
            body_hash,
            def.has_macro_export,
            def.has_local_inner_macros,
            def.has_rustc_builtin_macro,
            self.context.def_map.meta_data.edition,
        ));
        self.mod_data
            .add_legacy_macro(def.name.clone(), MacroDefInfo::Decl(def_info.clone()));
        self.legacy_macros.insert(def.name.clone(), def_info);

        if def.has_macro_export && !self.context.is_hanging_mode() {
            let visibility = Visibility::Public;
            let vis_item = VisItem::new(macro_path, visibility.clone(), false, false, true);
            let per_ns = PerNs::macros(vis_item);
            self.add_item(&self.context.def_map.root, &def.name, per_ns, &visibility);
        }
    }

    fn collect_macro2_def(&mut self, def: &Macro2DefLight) {
        let macro_path = self.mod_data.path.append(def.name.clone());
        // Save the macro body for later use
        self.mod_data.macros2.write().insert(
            def.name.clone(),
            Arc::new(DeclMacro2DefInfo::new(
                self.mod_data.crate_,
                macro_path.clone(),
                def.body.clone(),
                def.body_hash,
                def.has_rustc_builtin_macro,
                self.context.def_map.meta_data.edition,
            )),
        );

        // Add the macro to the scope
        let visibility = self.convert_visibility(&def.visibility, true);
        let vis_item = VisItem::new(macro_path, visibility.clone(), false, false, true);
        let per_ns = PerNs::macros(vis_item);
        self.add_item(&self.mod_data, &def.name, per_ns, &visibility);
    }

    fn collect_impl(&mut self, impl_: &ImplLight) {
        if !impl_.is_deeply_enabled_by_cfg || !self.records_impls() {
            return;
        }
        for fingerprint in &impl_.fingerprints {
            self.context.def_map.add_impl(fingerprint, &self.mod_data);
        }
    }
}

/// The file `node` is the root of, unless it is a code fragment.
fn file_of_items_owner(node: &PsiNode<RsFileNode>) -> Option<RsFile> {
    if RsCodeFragment::from_psi_node(node.upcast()).is_some() {
        return None;
    }
    Some(RsFile::new(node.clone()))
}

/// The stub tree and the stub of `owner`, building them if `owner` has no attached stub.
fn get_or_build_stub(db: &RoverDb, owner: &AnyRsItemsOwner) -> Option<(Arc<StubTree>, StubId)> {
    if matches!(
        owner,
        AnyRsItemsOwner::File(_) | AnyRsItemsOwner::ReplCodeFragment(_)
    ) {
        let file = RsFileBase::from_psi_node(owner.psi())?;
        return file
            .get_or_build_file_stub(db)
            .map(|tree| (tree, StubTree::ROOT));
    }
    // Note that the attached stub and the built stub have consistent (equal) path stub offsets.
    // See also `create_dollar_crate_helper`.
    if let Some(stub) = owner.psi().stub(db) {
        return Some((stub.tree().clone(), stub.id()));
    }
    match owner {
        AnyRsItemsOwner::Block(block) => {
            let tree = block.try_syntax_node(db)?.build_stub()?;
            Some((Arc::new(tree), StubTree::ROOT))
        }
        AnyRsItemsOwner::ModItem(mod_item) => {
            let syntax = mod_item.try_syntax(db)?;
            let root = syntax.root();
            if RsCodeFragment::from_root(&root).is_some() {
                return None;
            }
            RsFile::from_root(&root)?;
            let tree = RsStubBuilder::build(&root);
            let stub_id = tree.find(SyntaxNodePtr::new(&syntax))?;
            Some((Arc::new(tree), stub_id))
        }
        AnyRsItemsOwner::File(_) | AnyRsItemsOwner::ReplCodeFragment(_) => None,
    }
}

pub trait ModCollectorRsFileBaseExt {
    /// The stub tree of the file; its root is the file stub.
    fn get_or_build_file_stub(&self, db: &RoverDb) -> Option<Arc<StubTree>>;
}

impl ModCollectorRsFileBaseExt for RsFileBase {
    fn get_or_build_file_stub(&self, db: &RoverDb) -> Option<Arc<StubTree>> {
        let green_stub_tree = match self {
            RsFileBase::File(file) => file.stub(db).map(|stub| stub.tree().clone()),
            // We don't attach stubs to code fragments
            RsFileBase::CodeFragment(_) => None,
        };
        let tree = green_stub_tree
            .or_else(|| {
                let root = self.psi().try_syntax(db)?;
                Some(Arc::new(RsStubBuilder::build(&root)))
            })
            .filter(|tree| {
                RsStubNode::root(tree)
                    .is_some_and(|root| matches!(root.payload(), RsStubPayload::File(_)))
            });
        if tree.is_none() {
            let path = self
                .psi()
                .file_id()
                .and_then(|file_id| db.file_path(file_id))
                .map(|path| path.to_string())
                .unwrap_or_default();
            tracing::error!(target: RESOLVE_LOG, "No stub for file {path}");
        }
        tree
    }
}

impl ModCollectorRsFileBaseExt for RsFile {
    fn get_or_build_file_stub(&self, db: &RoverDb) -> Option<Arc<StubTree>> {
        RsFileBase::File(self.clone()).get_or_build_file_stub(db)
    }
}

/// `#![macro_use]` inside the file (in contrast to `#[macro_use]` on the mod declaration).
fn has_macro_use_inner(db: &RoverDb, file: &RsFile, crate_: &CrateRef) -> bool {
    let stub = file.stub(db);
    if let Some(RsStubPayload::File(file_stub)) = stub
        .as_ref()
        .and_then(|stub| stub.payload::<RsStubPayload>())
        && !file_stub.may_have_macro_use()
    {
        return false;
    }
    file.psi_node()
        .get_query_attributes(db, Some(crate_), stub.as_ref(), false)
        .has_atom_attribute(db, "macro_use")
}

impl CrateDefMap {
    /// `#[macro_use] extern crate <name>;` - imports macros.
    pub fn import_extern_crate_macros(&self, extern_crate_name: &str) {
        let Some(extern_crate_def_map) = self.resolve_extern_crate_as_def_map(extern_crate_name)
        else {
            return;
        };
        self.import_all_macros_exported(extern_crate_def_map);
    }
}

/// <https://doc.rust-lang.org/reference/visibility-and-privacy.html#pubin-path-pubcrate-pubsuper-and-pubself>
fn resolve_restricted_visibility(path: &[SmolStr], containing_mod: &ModData) -> Option<Visibility> {
    // Note: complex cases like `pub(in self::super::foo)` are not supported
    if path.iter().all(|segment| segment == "super") {
        containing_mod
            .get_nth_parent(path.len())
            .map(|it| it.visibility_in_self())
    } else {
        // Note: Can't use `child_modules` here, because it will not contain our parent modules
        // (yet)
        let mut parents: Vec<Arc<ModData>> = containing_mod.parents().collect();
        parents.reverse();
        parents
            .get(path.len())
            .filter(|it| *it.path.segments == *path)
            .map(|it| it.visibility_in_self())
    }
}

impl ModData {
    fn get_owned_directory(&self, db: &RoverDb) -> Option<FileId> {
        let owned_directory_id = self.owned_directory_id?;
        db.vfs().file(owned_directory_id).map(|it| it.file_id())
    }

    fn as_virtual_file(&self, db: &RoverDb) -> Option<FileId> {
        debug_assert!(self.is_rs_file());
        let file_id = self.file_id?;
        match db.vfs().file(file_id) {
            Some(file) => Some(file.file_id()),
            None => {
                tracing::error!(target: RESOLVE_LOG, "Can't find VirtualFile for {self}");
                None
            }
        }
    }
}

struct ChildMod<'s> {
    name: SmolStr,
    has_macro_use: bool,
    kind: ChildModKind<'s>,
}

enum ChildModKind<'s> {
    Inline { mod_: RsStubNode<'s> },
    File { file: RsFile },
}

impl ChildMod<'_> {
    /// Have to pass `path_attribute`, because the path attribute of `RsFile` triggers resolve.
    /// See also: `RsMod::get_owned_directory`.
    fn get_owned_directory(
        &self,
        db: &RoverDb,
        parent_mod: &ModData,
        parent_owned_directory: Option<FileId>,
        path_attribute: Option<&str>,
    ) -> Option<FileId> {
        if let ChildModKind::File { file } = &self.kind
            && self.name == MOD_RS_FILE
        {
            return parent_directory(db, file.file_id()?);
        }

        let (parent_directory_id, path) = match path_attribute {
            Some(path_attribute) => match &self.kind {
                ChildModKind::File { file } => return parent_directory(db, file.file_id()?),
                ChildModKind::Inline { .. } if parent_mod.is_rs_file() => (
                    parent_mod
                        .as_virtual_file(db)
                        .and_then(|file| parent_directory(db, file)),
                    path_attribute,
                ),
                ChildModKind::Inline { .. } => (parent_owned_directory, path_attribute),
            },
            None => (parent_owned_directory, self.name.as_str()),
        };
        let parent_directory_id = parent_directory_id?;

        // Don't strip the extension by file name to correctly process relative paths like `./foo`
        let path = to_system_independent_name(path);
        let directory_path = path.strip_suffix(".rs").unwrap_or(&path);
        find_file_by_maybe_relative_path(db, parent_directory_id, directory_path)
    }
}

pub fn record_child_file_in_unusual_location(
    db: &RoverDb,
    parent: &ModData,
    child_file_id: FileId,
) {
    let vfs = db.vfs();
    let Some(child_file) = vfs.file(child_file_id) else {
        return;
    };
    let Some(child_directory) = child_file.parent() else {
        return;
    };
    let child_directory_path = child_directory.path();
    for mod_data in parent.parents() {
        let Some(contained_directory) = mod_data
            .directory_contained_all_child_files()
            .and_then(|it| vfs.file(it))
        else {
            continue;
        };
        if child_directory_path.starts_with(&contained_directory.path()) {
            return;
        }
        let Some(common_ancestor) =
            std::iter::successors(Some(contained_directory), |it| it.parent())
                .find(|it| child_directory_path.starts_with(&it.path()))
        else {
            continue;
        };
        mod_data.set_directory_contained_all_child_files(Some(common_ancestor.file_id()));
    }
}

fn parent_directory(db: &RoverDb, file_id: FileId) -> Option<FileId> {
    db.vfs()
        .file(file_id)?
        .parent()
        .map(|parent| parent.file_id())
}

fn find_file_by_maybe_relative_path(db: &RoverDb, directory: FileId, path: &str) -> Option<FileId> {
    db.vfs()
        .file(directory)?
        .find_file_by_maybe_relative_path(path)
        .map(|file| file.file_id())
}

/// IntelliJ's `FileUtil.toSystemIndependentName`.
fn to_system_independent_name(path: &str) -> String {
    path.replace('\\', "/")
}
