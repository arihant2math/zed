//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve2/ModCollector.kt

use std::sync::Arc;

use rover_base::ids::StubId;
use rover_db::RoverDb;
use rover_db::stubs::StubTree;
use rustc_hash::FxHashMap;
use smol_str::SmolStr;

use crate::psi::ext::AnyRsItemsOwner;
use crate::psi::rs_file::{RsFile, RsFileBase};
use crate::resolve2::crate_def_map::{
    CrateDefMap, FileId, MacroIndex, ModData, PerNs, VisItem, Visibility,
};
use crate::resolve2::def_collector::{DeclMacroDefInfo, MacroCallInfo};
use crate::resolve2::facade_build_def_map::CollectorContext;
use crate::resolve2::file_modification_tracker::HashCalculator;
use crate::resolve2::mod_collector_base::{
    ImportLight, ItemLight, Macro2DefLight, MacroCallLight, MacroDefLight, ModOrEnumItemLight,
    ModVisitor, ProcMacroCallLight, SimpleItemLight, VisibilityLight,
};
use crate::resolve2::util::DollarCrateHelper;
use crate::stubs::stub_implementations::RsStubNode;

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
    todo!()
}

pub fn collect_expanded_elements(
    db: &RoverDb,
    scope: RsStubNode<'_>,
    call: &MacroCallInfo,
    context: &mut ModCollectorContext<'_>,
    dollar_crate_helper: Option<&DollarCrateHelper>,
) {
    todo!()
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

    fn collect_mod(&mut self, mod_: RsStubNode<'_>, propagate_legacy_macros: bool) {
        todo!()
    }

    fn convert_to_vis_item(
        &self,
        item: &dyn ItemLight,
        is_mod_or_enum: bool,
        is_trait: bool,
        force_cfg_disabled_visibility: bool,
    ) -> VisItem {
        todo!()
    }

    fn try_collect_child_module(
        &mut self,
        item: &ModOrEnumItemLight,
        stub: RsStubNode<'_>,
        index: i32,
    ) -> Option<Arc<ModData>> {
        todo!()
    }

    fn collect_child_module(
        &mut self,
        child_mod: &ChildMod<'_>,
        is_deeply_enabled_by_cfg_outer: bool,
        is_enabled_by_cfg_inner: bool,
        path_attribute: Option<&str>,
        index: i32,
        parent_owned_directory: Option<FileId>,
    ) -> (Arc<ModData>, LegacyMacros) {
        todo!()
    }

    fn collect_enum_as_mod_data(
        &mut self,
        enum_: &ModOrEnumItemLight,
        enum_stub: RsStubNode<'_>,
    ) -> Arc<ModData> {
        todo!()
    }

    /// Propagates macro defs expanded from `foo!()` to `mod2`:
    /// ```text
    /// mod mod1;
    /// foo!();
    /// mod mod2;
    /// ```
    fn propagate_legacy_macros(&self, mod_data: &Arc<ModData>) {
        todo!()
    }

    fn convert_visibility(
        &self,
        visibility: &VisibilityLight,
        is_deeply_enabled_by_cfg: bool,
    ) -> Visibility {
        todo!()
    }

    /// See also `process_mod_decl_resolve_variants`.
    fn resolve_mod_decl(
        &mut self,
        name: &str,
        path_attribute: Option<&str>,
        parent_owned_directory: Option<FileId>,
    ) -> Option<RsFile> {
        todo!()
    }
}

impl ModVisitor for ModCollector<'_, '_> {
    fn collect_simple_item(&mut self, item: &SimpleItemLight) {
        todo!()
    }

    fn collect_mod_or_enum_item(&mut self, item: &ModOrEnumItemLight, stub: RsStubNode<'_>) {
        todo!()
    }

    fn collect_import(&mut self, import: &ImportLight) {
        todo!()
    }

    fn collect_macro_call(&mut self, call: &MacroCallLight, stub: RsStubNode<'_>) {
        todo!()
    }

    fn collect_proc_macro_call(&mut self, call: &ProcMacroCallLight) {
        todo!()
    }

    fn collect_macro_def(&mut self, def: &MacroDefLight) {
        todo!()
    }

    fn collect_macro2_def(&mut self, def: &Macro2DefLight) {
        todo!()
    }
}

/// The stub tree and the stub of `owner`, building them if `owner` has no attached stub.
fn get_or_build_stub(db: &RoverDb, owner: &AnyRsItemsOwner) -> Option<(Arc<StubTree>, StubId)> {
    todo!()
}

pub trait ModCollectorRsFileBaseExt {
    /// The stub tree of the file; its root is the file stub.
    fn get_or_build_file_stub(&self, db: &RoverDb) -> Option<Arc<StubTree>>;
}

impl ModCollectorRsFileBaseExt for RsFileBase {
    fn get_or_build_file_stub(&self, db: &RoverDb) -> Option<Arc<StubTree>> {
        todo!()
    }
}

impl ModCollectorRsFileBaseExt for RsFile {
    fn get_or_build_file_stub(&self, db: &RoverDb) -> Option<Arc<StubTree>> {
        RsFileBase::File(self.clone()).get_or_build_file_stub(db)
    }
}

impl CrateDefMap {
    /// `#[macro_use] extern crate <name>;` - imports macros.
    pub fn import_extern_crate_macros(&self, extern_crate_name: &str) {
        todo!()
    }
}

/// <https://doc.rust-lang.org/reference/visibility-and-privacy.html#pubin-path-pubcrate-pubsuper-and-pubself>
fn resolve_restricted_visibility(path: &[SmolStr], containing_mod: &ModData) -> Option<Visibility> {
    todo!()
}

impl ModData {
    fn get_owned_directory(&self, db: &RoverDb) -> Option<FileId> {
        todo!()
    }

    fn as_virtual_file(&self, db: &RoverDb) -> Option<FileId> {
        todo!()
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
        todo!()
    }
}

pub fn record_child_file_in_unusual_location(
    db: &RoverDb,
    parent: &ModData,
    child_file_id: FileId,
) {
    todo!()
}
