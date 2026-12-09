//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve2/DefCollector.kt

use std::fmt;
use std::sync::{Arc, OnceLock};

use rover_base::stdext::HashCode;
use rover_cargo::project::workspace::ProcMacroArtifact;
use rover_db::RoverDb;
use rover_db::stubs::StubTree;
use rover_syntax::generated::nodes::RsMacroBody;
use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;

use crate::crate_::{CratePersistentId, CrateRef};
use crate::macros::errors::MacroExpansionError;
use crate::macros::shared_cache::{ExpansionResultOk, MacroExpansionSharedCache};
use crate::macros::{FunctionLikeMacroExpander, MacroCallBody, RsMacroCallData, RsMacroData};
use crate::psi::rs_psi_factory::RsPsiFactory;
use crate::psi::{KnownProcMacroKind, RsProcMacroKind};
use crate::resolve::scope_entry::Namespaces;
use crate::resolve2::crate_def_map::{
    CrateDefMap, FileId, MacroIndex, ModData, ModPath, PerNs, VisItem, Visibility, VisibilityType,
};
use crate::resolve2::facade_build_def_map::CollectorContext;
use crate::resolve2::mod_collector::ModCollectorContext;
use crate::resolve2::util::DollarCrateMap;

const CONSIDER_INDETERMINATE_IMPORTS_AS_RESOLVED: bool = false;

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
    glob_imports: FxHashMap<Arc<ModData>, FxHashMap<Arc<ModData>, Visibility>>,
    resolved_imports: Vec<Import>,

    macro_expander: FunctionLikeMacroExpander,
    macro_expander_shared: Arc<MacroExpansionSharedCache<MacroExpansionError>>,

    macro_mix_hash_to_order: FxHashMap<HashCode, i32>,

    should_expand_macros: bool,

    recursion_limit: i32,
}

struct ExpansionInput {
    call: MacroCallInfo,
    def: MacroDefInfo,
}

struct ExpansionOutput {
    call: MacroCallInfo,
    def: MacroDefInfo,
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
        todo!()
    }

    pub fn collect(self) {
        todo!()
    }

    /// Import resolution.
    ///
    /// This is a fixed point algorithm. We resolve imports until no forward progress in
    /// resolving imports is made.
    fn resolve_imports(&mut self) {
        todo!()
    }

    fn resolve_import(&self, import: &Import) -> PartialResolvedImport {
        todo!()
    }

    fn record_resolved_import(&mut self, import: &Import) -> bool {
        todo!()
    }

    fn record_resolved_glob_import(&mut self, import: &Import, def: &PerNs) -> bool {
        todo!()
    }

    fn record_resolved_named_import(&mut self, import: &Import, def: &PerNs) -> bool {
        todo!()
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
        todo!()
    }

    /// All resolutions are imported with `visibility`, the visibilities in the `PerNs` values
    /// are ignored and overwritten.
    fn update_recursive(
        &self,
        mod_data: &Arc<ModData>,
        resolutions: &[(SmolStr, PerNs)],
        visibility: &Visibility,
        import_type: ImportType,
        depth: u32,
    ) -> bool {
        todo!()
    }

    fn push_trait_resolution_from_import(
        &self,
        mod_data: &ModData,
        def: &PerNs,
        visibility: &Visibility,
    ) -> bool {
        todo!()
    }

    fn expand_macros(&mut self) -> bool {
        todo!()
    }

    fn prepare_macro_call(
        &self,
        call: &MacroCallInfo,
        macros_to_expand: &mut Vec<ExpansionInput>,
    ) -> bool {
        todo!()
    }

    fn prepare_proc_macro_call(
        &mut self,
        call: &mut ProcMacroCallInfo,
        macros_to_expand: &mut Vec<ExpansionInput>,
    ) -> bool {
        todo!()
    }

    fn treat_as_identity_macro(&self, call: &ProcMacroCallInfo) {
        todo!()
    }

    fn expand_macros_in_parallel(&mut self, macros: Vec<ExpansionInput>) {
        todo!()
    }

    fn expand_macros_in_batch(&self, batch: Vec<ExpansionInput>) -> Vec<ExpansionOutput> {
        todo!()
    }

    fn expand_macro(&self, call: MacroCallInfo, def: MacroDefInfo) -> Option<ExpansionOutput> {
        todo!()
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
        todo!()
    }

    fn record_expansion(&mut self, result: ExpansionOutput) {
        todo!()
    }

    fn record_expansion_file_name(&mut self, call: &MacroCallInfo, mix_hash: HashCode) {
        todo!()
    }

    fn try_expand_include_macro_call(&mut self, call: &MacroCallInfoBase) -> bool {
        todo!()
    }

    fn expand_include_macro_call(&mut self, call: &MacroCallInfo) {
        todo!()
    }

    fn get_mod_collector_context_for_expanded_elements(
        &mut self,
        call: &MacroCallInfo,
    ) -> Option<ModCollectorContext<'_>> {
        todo!()
    }

    fn on_add_item(
        &self,
        mod_data: &Arc<ModData>,
        name: &str,
        per_ns: PerNs,
        visibility: &Visibility,
    ) -> bool {
        todo!()
    }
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
        todo!()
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
    body: OnceLock<Option<RsMacroBody>>,
}

impl DeclMacro2DefInfo {
    pub fn new(
        crate_: CratePersistentId,
        path: ModPath,
        body_text: String,
        body_hash: HashCode,
        has_rustc_builtin_macro: bool,
    ) -> DeclMacro2DefInfo {
        DeclMacro2DefInfo {
            crate_,
            path,
            body_text,
            body_hash,
            has_rustc_builtin_macro,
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
    body_hash: Option<HashCode>,
    depth: i32,
    dollar_crate_map: DollarCrateMap,

    end_of_attrs_offset: i32,
    fixup_rust_syntax_errors: bool,

    /// `Some` if we can fall back to the item (`RsProcMacroPsiUtil::can_fall_back_attr_macro_to_original_item`).
    pub original_item: Option<(VisItem, Namespaces, Option<RsProcMacroKind>)>,

    pub expanded_as_identity: bool,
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
            expanded_as_identity: false,
        }
    }

    pub fn into_macro_call_info(
        &self,
        db: &RoverDb,
        crate_: &CrateRef,
        attr: &ProcMacroCallInfoAttrInfo,
        derive_index: i32,
    ) -> Option<MacroCallInfo> {
        todo!()
    }

    fn lower_body(
        &self,
        db: &RoverDb,
        crate_: &CrateRef,
        attr_index: i32,
    ) -> Option<crate::resolve2::mod_collector_base::MacroCallBodyWithHash> {
        todo!()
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
}

impl fmt::Display for MacroCallInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        todo!()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MacroCallLightInfo {
    pub containing_mod: Arc<ModData>,
    pub macro_index: MacroIndex,
    pub kind: RsProcMacroKind,
}

/// "Invalid" means it belongs to a [`ModData`] which is no longer accessible from
/// `def_map.root` using [`ModData::child_modules`]. It could happen if there is a cfg-disabled
/// module, which we collect first (with its imports), and then a cfg-enabled module overrides
/// the previously created [`ModData`].
fn remove_invalid_imports_and_macro_calls(def_map: &CrateDefMap, context: &mut CollectorContext) {
    todo!()
}

fn collect_child_mods(mod_: &Arc<ModData>, all_mods: &mut FxHashSet<Arc<ModData>>) {
    todo!()
}

/// This is a workaround for some real-project cases. See:
/// - `RsUseResolveTest::test_import_adds_same_name_as_existing`
/// - <https://github.com/rust-lang/cargo/blob/875e0123259b0b6299903fe4aea0a12ecde9324f/src/cargo/util/mod.rs#L23>
fn sort_imports(imports: &mut [Import]) {
    todo!()
}

/// A faster alternative to `retain` that doesn't preserve element order. `filter` is allowed to
/// append to `list`. Returns `true` if any elements were removed.
fn in_place_remove_if<T>(
    list: &mut Vec<T>,
    filter: impl FnMut(&mut Vec<T>, usize) -> bool,
) -> bool {
    todo!()
}

fn split_in_batches<T>(list: Vec<T>, batch_size: usize) -> Vec<Vec<T>> {
    todo!()
}

pub fn push_resolution_from_import(mod_data: &ModData, name: &str, def: PerNs) -> bool {
    todo!()
}

fn merge_resolution_from_import(
    mod_data: &ModData,
    name: &str,
    def: PerNs,
    def_existing: PerNs,
) -> bool {
    todo!()
}

fn merge_resolution_one_ns(vis_items: &[VisItem], vis_items_existing: &[VisItem]) -> Vec<VisItem> {
    todo!()
}

fn merge_resolution_one_ns_multiresolve(
    vis_items: &[VisItem],
    vis_items_existing: &[VisItem],
) -> Vec<VisItem> {
    todo!()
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
    }
}
