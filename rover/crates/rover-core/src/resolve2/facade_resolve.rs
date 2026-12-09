//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve2/FacadeResolve.kt

use std::sync::Arc;

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsEnumItem, RsMacroCall, RsMetaItem, RsPath};
use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;

use crate::crate_::{CratePersistentId, CrateRef};
use crate::macros::errors::ResolveMacroWithoutPsiError;
use crate::macros::{RsMacroData, RsMacroDataWithHash};
use crate::psi::element::{
    AnyRsElement, AnyRsMod, AnyRsNamedElement, FromPsiNode, PsiNode, RsNode,
};
use crate::psi::ext::{AnyRsItemsOwner, AnyRsPossibleMacroCall};
use crate::psi::rs_file::RsFile;
use crate::resolve::AnyScopeEntry;
use crate::resolve::RsResolveProcessorBase;
use crate::resolve::scope_entry::{Namespace, Namespaces, VisibilityFilter};
use crate::resolve2::crate_def_map::{
    CrateDefMap, MacroIndex, ModData, ModPath, VisItem, Visibility,
};
use crate::resolve2::def_collector::{MacroDefInfo, ProcMacroDefInfo};

pub fn process_item_declarations_in_mod(
    db: &RoverDb,
    scope: &AnyRsMod,
    ns: Namespaces,
    processor: &mut dyn RsResolveProcessorBase<AnyScopeEntry>,
    with_private_imports: bool,
) -> bool {
    todo!()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ItemProcessingMode {
    WithoutPrivateImports,
    WithPrivateImports,
    WithPrivateImportsNExternCrates,
}

impl ItemProcessingMode {
    pub fn with_extern_crates(self) -> bool {
        match self {
            ItemProcessingMode::WithoutPrivateImports | ItemProcessingMode::WithPrivateImports => {
                false
            }
            ItemProcessingMode::WithPrivateImportsNExternCrates => true,
        }
    }
}

pub fn process_item_declarations(
    db: &RoverDb,
    scope: &AnyRsItemsOwner,
    ns: Namespaces,
    processor: &mut dyn RsResolveProcessorBase<AnyScopeEntry>,
    ipm: ItemProcessingMode,
) -> bool {
    todo!()
}

pub fn process_item_declarations_using_mod_info(
    db: &RoverDb,
    scope_is_mod: bool,
    info: &RsModInfo,
    ns: Namespaces,
    processor: &mut dyn RsResolveProcessorBase<AnyScopeEntry>,
    ipm: ItemProcessingMode,
) -> bool {
    todo!()
}

/// `macro_path` is needed to filter textual scoped macros if the path is unqualified.
pub fn process_macros(
    db: &RoverDb,
    scope: &AnyRsItemsOwner,
    processor: &mut dyn RsResolveProcessorBase<AnyScopeEntry>,
    macro_path: &PsiNode<RsPath>,
) -> bool {
    todo!()
}

impl ModData {
    fn process_macros(
        &self,
        db: &RoverDb,
        macro_path: &PsiNode<RsPath>,
        processor: &mut dyn RsResolveProcessorBase<AnyScopeEntry>,
        info: &RsModInfo,
    ) -> bool {
        todo!()
    }

    fn process_scoped_macros(
        &self,
        db: &RoverDb,
        processor: &mut dyn RsResolveProcessorBase<AnyScopeEntry>,
        info: &RsModInfo,
        filter: &dyn Fn(&str) -> bool,
    ) -> bool {
        todo!()
    }
}

fn filter_macros_by_index(
    macro_infos: &[MacroDefInfo],
    macro_index: Option<&MacroIndex>,
) -> Option<MacroDefInfo> {
    todo!()
}

pub trait FacadeResolveRsPossibleMacroCallExt {
    fn resolve_to_macro_using_new_resolve(&self, db: &RoverDb) -> Option<AnyRsNamedElement>;
}

impl FacadeResolveRsPossibleMacroCallExt for AnyRsPossibleMacroCall {
    fn resolve_to_macro_using_new_resolve(&self, db: &RoverDb) -> Option<AnyRsNamedElement> {
        todo!()
    }
}

pub trait FacadeResolveRsMacroCallExt {
    /// Resolve without PSI is needed to prevent caching an incomplete result in
    /// `expanded_items_cached`. Consider:
    /// - The macro expansion task wants to expand some macro
    /// - Firstly we resolve the macro path
    /// - It can trigger items resolve (`process_item_declarations`). E.g. if the macro path has
    ///   two segments - we need to resolve the first segment as a mod
    /// - `process_item_declarations` uses `expanded_items_cached` which will try to expand all
    ///   macros in scope, which results in recursion, which is prevented by returning `None`
    ///   from macro expansion, therefore the result of `expanded_items_cached` is incomplete
    ///   (and cached)
    fn resolve_to_macro_without_psi(
        &self,
        db: &RoverDb,
    ) -> Result<RsMacroDataWithHash<RsMacroData>, ResolveMacroWithoutPsiError>;

    /// See [`FacadeResolveRsMacroCallExt::resolve_to_macro_without_psi`].
    fn resolve_to_macro_and_get_containing_crate(&self, db: &RoverDb) -> Option<CrateRef>;

    /// See [`FacadeResolveRsMacroCallExt::resolve_to_macro_without_psi`].
    fn resolve_to_macro_and_process_local_inner_macros(
        &self,
        db: &RoverDb,
        processor: &mut dyn RsResolveProcessorBase<AnyScopeEntry>,
    ) -> Option<bool>;
}

impl FacadeResolveRsMacroCallExt for PsiNode<RsMacroCall> {
    fn resolve_to_macro_without_psi(
        &self,
        db: &RoverDb,
    ) -> Result<RsMacroDataWithHash<RsMacroData>, ResolveMacroWithoutPsiError> {
        todo!()
    }

    fn resolve_to_macro_and_get_containing_crate(&self, db: &RoverDb) -> Option<CrateRef> {
        todo!()
    }

    fn resolve_to_macro_and_process_local_inner_macros(
        &self,
        db: &RoverDb,
        processor: &mut dyn RsResolveProcessorBase<AnyScopeEntry>,
    ) -> Option<bool> {
        todo!()
    }
}

fn resolve_to_macro_info(
    db: &RoverDb,
    call: &AnyRsPossibleMacroCall,
) -> Option<(MacroDefInfo, RsModInfo)> {
    todo!()
}

pub trait FacadeResolveRsMetaItemExt {
    fn resolve_to_proc_macro_without_psi(
        &self,
        db: &RoverDb,
        check_is_macro_attr: bool,
    ) -> Option<Arc<ProcMacroDefInfo>>;
}

impl FacadeResolveRsMetaItemExt for PsiNode<RsMetaItem> {
    fn resolve_to_proc_macro_without_psi(
        &self,
        db: &RoverDb,
        check_is_macro_attr: bool,
    ) -> Option<Arc<ProcMacroDefInfo>> {
        todo!()
    }
}

fn resolve_to_macro_def_info(
    db: &RoverDb,
    call: &PsiNode<RsMacroCall>,
    containing_mod_info: &RsModInfo,
) -> Option<MacroDefInfo> {
    todo!()
}

fn get_macro_index_in_parent(
    db: &RoverDb,
    item: &PsiNode<RsNode>,
    parent: &PsiNode<RsNode>,
) -> i32 {
    todo!()
}

pub trait FacadeResolvePsiElementExt {
    fn find_item_with_macro_index(
        &self,
        db: &RoverDb,
        macro_index_in_parent: i32,
    ) -> Option<PsiNode<RsNode>>;
}

impl FacadeResolvePsiElementExt for PsiNode<RsNode> {
    fn find_item_with_macro_index(
        &self,
        db: &RoverDb,
        macro_index_in_parent: i32,
    ) -> Option<PsiNode<RsNode>> {
        todo!()
    }
}

fn path_segments(db: &RoverDb, path: &PsiNode<RsPath>) -> Option<Vec<SmolStr>> {
    todo!()
}

/// The adjustment is performed according to `get_path_kind`:
/// - If the macro call is expanded from a macro def with
///   `#[macro_export(local_inner_macros)]` attribute:
///   before: `foo!();`
///   after:  `IntellijRustDollarCrate::12345::foo!();` (`12345` is the crate id)
/// - If the macro call starts with `MACRO_DOLLAR_CRATE_IDENTIFIER`:
///   before: `IntellijRustDollarCrate::foo!();`
///   after:  `IntellijRustDollarCrate::12345::foo!();` (`12345` is the crate id)
///
/// See also `process_macro_call_path_resolve_variants` and
/// `find_dependency_crate_by_name_path`.
fn path_segments_adjusted(db: &RoverDb, path: &PsiNode<RsPath>) -> Option<Vec<SmolStr>> {
    todo!()
}

/// Similar to `path_segments_adjusted`, but doesn't take into account
/// `#[macro_export(local_inner_macros)]`.
fn path_segments_adjusted_for_attr_macro(
    db: &RoverDb,
    path: &PsiNode<RsPath>,
) -> Option<Vec<SmolStr>> {
    todo!()
}

#[derive(Clone)]
pub struct RsModInfo {
    pub def_map: Arc<CrateDefMap>,
    pub mod_data: Arc<ModData>,
    pub crate_: CrateRef,
    pub data_psi_helper: Option<Arc<dyn DataPsiHelper>>,
}

impl RsModInfo {
    pub fn new(
        def_map: Arc<CrateDefMap>,
        mod_data: Arc<ModData>,
        crate_: CrateRef,
        data_psi_helper: Option<Arc<dyn DataPsiHelper>>,
    ) -> RsModInfo {
        RsModInfo {
            def_map,
            mod_data,
            crate_,
            data_psi_helper,
        }
    }

    pub fn get_macro_index(
        &self,
        db: &RoverDb,
        element: &AnyRsElement,
        element_crate: &CrateRef,
    ) -> Option<MacroIndex> {
        todo!()
    }

    fn get_mod_data(
        &self,
        db: &RoverDb,
        mod_: &AnyRsMod,
        mod_crate: CratePersistentId,
    ) -> Option<Arc<ModData>> {
        todo!()
    }

    fn find_mod_data(&self, path: &ModPath) -> Option<Arc<ModData>> {
        todo!()
    }
}

impl std::fmt::Debug for RsModInfo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RsModInfo")
            .field("def_map", &self.def_map)
            .field("mod_data", &self.mod_data)
            .field("crate_", &self.crate_)
            .finish_non_exhaustive()
    }
}

pub trait DataPsiHelper: Send + Sync {
    fn psi_to_data(&self, db: &RoverDb, scope: &AnyRsItemsOwner) -> Option<Arc<ModData>>;
    fn data_to_psi(&self, db: &RoverDb, data: &ModData) -> Option<AnyRsItemsOwner>;
    fn find_mod_data(&self, _path: &ModPath) -> Option<Arc<ModData>> {
        None
    }
}

/// See also `get_nearest_ancestor_mod_info`.
pub fn get_mod_info(db: &RoverDb, scope: &AnyRsItemsOwner) -> Option<RsModInfo> {
    todo!()
}

fn get_def_map(db: &RoverDb, crate_: &CrateRef) -> Option<Arc<CrateDefMap>> {
    todo!()
}

/// E.g. `fn func() { mod foo { ... } }`.
fn is_local(db: &RoverDb, mod_: &AnyRsMod) -> bool {
    todo!()
}

/// "Shadowed by other mod" means that the [`ModData`] is not accessible from
/// [`CrateDefMap::root`] through [`ModData::child_modules`].
fn is_mod_shadowed_by_other_mod(
    db: &RoverDb,
    mod_: &AnyRsMod,
    mod_data: &ModData,
    crate_: &CrateRef,
) -> bool {
    todo!()
}

pub trait FacadeResolveMapExt<T> {
    fn entries_with_names(&self, names: Option<&FxHashSet<SmolStr>>) -> Vec<(SmolStr, T)>;
}

impl<T: Clone> FacadeResolveMapExt<T> for FxHashMap<SmolStr, T> {
    fn entries_with_names(&self, names: Option<&FxHashSet<SmolStr>>) -> Vec<(SmolStr, T)> {
        match names {
            Some(names) if !names.is_empty() => names
                .iter()
                .filter_map(|name| Some((name.clone(), self.get(name)?.clone())))
                .collect(),
            _ => self
                .iter()
                .map(|(name, value)| (name.clone(), value.clone()))
                .collect(),
        }
    }
}

impl Visibility {
    /// Creates a filter which determines whether an item with `self` visibility is visible
    /// from a specific `RsMod`.
    fn create_filter(&self) -> VisibilityFilter {
        todo!()
    }
}

impl VisItem {
    fn scoped_macro_to_psi_rs_mod_info(
        &self,
        db: &RoverDb,
        info: &RsModInfo,
    ) -> Option<AnyRsNamedElement> {
        todo!()
    }

    fn scoped_macro_to_psi_rs_items_owner(
        &self,
        db: &RoverDb,
        containing_scope: &AnyRsItemsOwner,
    ) -> Option<AnyRsNamedElement> {
        todo!()
    }

    pub fn to_psi(&self, db: &RoverDb, info: &RsModInfo, ns: Namespace) -> Vec<AnyRsNamedElement> {
        todo!()
    }

    fn is_enabled_by_cfg(&self) -> bool {
        self.visibility != Visibility::CfgDisabled
    }
}

impl MacroDefInfo {
    /// Can return `None`, e.g. if the macro definition is itself expanded.
    fn legacy_macro_to_psi(
        &self,
        db: &RoverDb,
        containing_scope: &AnyRsItemsOwner,
        info: &RsModInfo,
    ) -> Option<AnyRsElement> {
        todo!()
    }
}

fn matches_is_enabled_by_cfg(db: &RoverDb, item_psi: &AnyRsNamedElement, item: &VisItem) -> bool {
    todo!()
}

impl ModPath {
    fn to_scope(&self, db: &RoverDb, info: &RsModInfo) -> Vec<AnyRsItemsOwner> {
        todo!()
    }

    /// The `RsMod`s or `RsEnumItem`s of the path.
    fn to_rs_mod_or_enum(&self, db: &RoverDb, info: &RsModInfo) -> Vec<AnyRsNamedElement> {
        todo!()
    }
}

impl ModData {
    fn to_rs_enum(&self, db: &RoverDb, info: &RsModInfo) -> Vec<PsiNode<RsEnumItem>> {
        todo!()
    }

    pub fn to_rs_mod_rs_mod_info(&self, db: &RoverDb, info: &RsModInfo) -> Vec<AnyRsMod> {
        todo!()
    }

    pub fn to_scope(&self, db: &RoverDb, info: &RsModInfo) -> Vec<AnyRsItemsOwner> {
        todo!()
    }

    pub fn to_rs_mod(&self, db: &RoverDb) -> Vec<AnyRsMod> {
        todo!()
    }

    fn to_rs_mod_nullable(&self, db: &RoverDb) -> Vec<AnyRsMod> {
        todo!()
    }
}

impl CrateDefMap {
    pub fn root_as_rs_mod(&self, db: &RoverDb) -> Option<AnyRsMod> {
        let mut mods = self.root.to_rs_mod(db);
        if mods.len() == 1 { mods.pop() } else { None }
    }
}

fn get_expanded_items_with_name<T: FromPsiNode>(
    db: &RoverDb,
    owner: &AnyRsItemsOwner,
    name: &str,
) -> Vec<T> {
    todo!()
}

pub fn find_file_inclusion_points_for(db: &RoverDb, file: &RsFile) -> Vec<FileInclusionPoint> {
    todo!()
}

#[derive(Debug, Clone)]
pub struct FileInclusionPoint {
    pub def_map: Arc<CrateDefMap>,
    pub mod_data: Arc<ModData>,
    /// Non-`None` if the file is included via `include!` macro.
    pub include_macro_index: Option<MacroIndex>,
}
