//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve2/FacadeResolve.kt

use std::sync::Arc;

use indexmap::IndexMap;
use rover_base::ids::FileId;
use rover_cargo::project::workspace::PackageOrigin;
use rover_db::{CacheKey, CacheNs, Deps, RoverDb};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{
    RsBlock, RsEnumItem, RsMacroCall, RsMetaItem, RsModItem, RsPath,
};
use rover_syntax::red::TreeOrigin;
use rustc_hash::{FxBuildHasher, FxHashMap, FxHashSet};
use smol_str::SmolStr;

use crate::crate_::impl_::{DoctestCrate, FakeDetachedCrate};
use crate::crate_::{CrateGraphServiceExt, CratePersistentId, CrateRef};
use crate::macros::decl::MACRO_DOLLAR_CRATE_IDENTIFIER;
use crate::macros::errors::ResolveMacroWithoutPsiError;
use crate::macros::rs_expanded_element::{
    AnyRsExpandedElement, RsExpandedElement, RsExpandedElementPsiElementExt,
};
use crate::macros::{RsMacroData, RsMacroDataWithHash};
use crate::psi::RsProcMacroKind;
use crate::psi::completion_utils::original_or_self;
use crate::psi::element::{
    AnyRsElement, AnyRsItemElement, AnyRsMod, AnyRsNamedElement, FromPsiNode, PsiElement, PsiNode,
    RsElement, RsNode,
};
use crate::psi::ext::{
    AnyRsAttrProcMacroOwner, AnyRsItemsOwner, AnyRsPossibleMacroCall, CfgUtilsExt, PsiElementExt,
    RsDocAndAttributeOwner, RsDocAndAttributeOwnerExt, RsElementExt, RsEnumItemExt, RsFunctionExt,
    RsItemsOwnerExt, RsMetaItemExt, RsMod, RsNamedElement, RsPathExt, RsPossibleMacroCallExt,
    RsPossibleMacroCallKind, RsReferenceElementBase,
};
use crate::psi::proc_macro_attribute::ProcMacroAttribute;
use crate::psi::rs_code_fragment::RsCodeFragment;
use crate::psi::rs_code_fragment_factory::TMP_MOD_NAME;
use crate::psi::rs_file::{RsFile, RsFileBase};
use crate::psi::rs_proc_macro_psi_util::RsProcMacroPsiUtil;
use crate::psi::rs_psi_manager::rust_structure_or_any_psi_modification_tracker;
use crate::resolve::AnyScopeEntry;
use crate::resolve::RsResolveProcessorBase;
use crate::resolve::known_items::KNOWN_DERIVABLE_TRAITS;
use crate::resolve::name_resolution::{NameResolutionRsPathExt, NameResolutionTestmarks};
use crate::resolve::namespace::{ENUM_VARIANT_NS, MACROS, NamespaceRsNamedElementExt, TYPES};
use crate::resolve::processors::ProcessorsRsResolveProcessorExt;
use crate::resolve::ref_::{ResolveCacheDependency, RsResolveCache};
use crate::resolve::scope_entry::{Namespace, Namespaces, VisibilityFilter, VisibilityStatus};
use crate::resolve2::crate_def_map::{
    CrateDefMap, MacroIndex, ModData, ModPath, RESOLVE_LOG, VisItem, Visibility,
};
use crate::resolve2::def_collector::{MacroDefInfo, ProcMacroDefInfo};
use crate::resolve2::def_map_service::DefMapServiceExt;
use crate::resolve2::detached_def_map::{get_detached_mod_info, get_doctest_mod_info};
use crate::resolve2::hanging_mod_data::{
    HANGING_MOD_INFO_DEPS, get_hanging_mod_info, get_hanging_mod_info_with_context_info,
    get_local_mod_info, get_nearest_ancestor_mod_info, get_tmp_mod_info,
};
use crate::resolve2::mod_collector_base::{
    ModCollectorBasePsiElementExt, ModCollectorBaseStubElementExt,
};
use crate::resolve2::path_resolution::{
    PathResolutionMacroDefInfoListExt, PathResolutionRsMacroListExt, ResolveMode,
};
use crate::resolve2::util::{THashMapBase, THashMapValues};
use crate::stubs::common::{RsAttrProcMacroOwnerPsiOrStub, RsAttributeOwnerPsiOrStub};
use crate::stubs::stub_implementations::{RsStubNode, RsStubPayload};

pub fn process_item_declarations_in_mod(
    db: &RoverDb,
    scope: &AnyRsMod,
    ns: Namespaces,
    processor: &mut dyn RsResolveProcessorBase<AnyScopeEntry>,
    with_private_imports: bool,
) -> bool {
    let ipm = if with_private_imports {
        ItemProcessingMode::WithPrivateImports
    } else {
        ItemProcessingMode::WithoutPrivateImports
    };
    process_item_declarations(db, &scope.clone().into(), ns, processor, ipm)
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
    let Some(info) = get_mod_info(db, scope) else {
        return false;
    };
    let scope_is_mod = AnyRsMod::can_cast(scope.raw_kind());
    process_item_declarations_using_mod_info(db, scope_is_mod, &info, ns, processor, ipm)
}

pub fn process_item_declarations_using_mod_info(
    db: &RoverDb,
    scope_is_mod: bool,
    info: &RsModInfo,
    ns: Namespaces,
    processor: &mut dyn RsResolveProcessorBase<AnyScopeEntry>,
    ipm: ItemProcessingMode,
) -> bool {
    let def_map = &info.def_map;
    let mod_data = &info.mod_data;
    let entries = t_map_entries_with_names(
        &mod_data.visible_items.read(),
        processor.names(),
        |per_ns| per_ns,
    );
    let mut elements: IndexMap<AnyRsNamedElement, (Namespaces, VisibilityFilter), FxBuildHasher> =
        IndexMap::default();
    for (name, per_ns) in entries {
        for (vis_items, namespace) in per_ns.get_vis_items_by_namespace() {
            if !ns.contains_ns(namespace) {
                continue;
            }
            for vis_item in vis_items {
                if ipm == ItemProcessingMode::WithoutPrivateImports
                    && vis_item.visibility == Visibility::Invisible
                {
                    continue;
                }
                if namespace == Namespace::Types
                    && vis_item.visibility.is_invisible()
                    && def_map.extern_prelude.read().contains_key(&name)
                {
                    continue;
                }
                let visibility_filter = vis_item.visibility.create_filter();
                for element in vis_item.to_psi(db, info, namespace) {
                    elements
                        .entry(element)
                        .or_insert_with(|| (Namespaces::empty(), visibility_filter.clone()))
                        .0 |= Namespaces::from(namespace);
                }
            }
        }
        for (element, (namespaces, visibility_filter)) in elements.drain(..) {
            if processor.process_with_visibility(&name, element, namespaces, visibility_filter) {
                return true;
            }
        }
    }

    if processor.names().is_none() && ns.contains_ns(Namespace::Types) {
        let unnamed_trait_imports: Vec<(ModPath, Visibility)> = mod_data
            .unnamed_trait_imports
            .read()
            .iter()
            .map(|(path, visibility)| (path.clone(), visibility.clone()))
            .collect();
        for (trait_path, trait_visibility) in unnamed_trait_imports {
            let visibility_filter = trait_visibility.create_filter();
            let trait_ = VisItem::new(trait_path, trait_visibility, false, false, true);
            for trait_psi in trait_.to_psi(db, info, Namespace::Types) {
                if processor.process_with_visibility(
                    "_",
                    trait_psi,
                    TYPES,
                    visibility_filter.clone(),
                ) {
                    return true;
                }
            }
        }
    }

    if ipm.with_extern_crates() && ns.contains_ns(Namespace::Types) && scope_is_mod {
        let extern_prelude = def_map
            .extern_prelude
            .read()
            .entries_with_names(processor.names());
        for (name, extern_crate) in extern_prelude {
            let existing_item_in_scope = mod_data.visible_items.read().get(name.as_str());
            if existing_item_in_scope
                .is_some_and(|it| it.types.iter().any(|it| !it.visibility.is_invisible()))
            {
                continue;
            }
            let Some(extern_crate_root) = def_map
                .get_def_map(extern_crate)
                .and_then(|extern_crate_def_map| extern_crate_def_map.root_as_rs_mod(db))
            else {
                continue;
            };
            if processor.process_simple(&name, TYPES, extern_crate_root) {
                return true;
            }
        }
    }

    false
}

/// `macro_path` is needed to filter textual scoped macros if the path is unqualified.
pub fn process_macros(
    db: &RoverDb,
    scope: &AnyRsItemsOwner,
    processor: &mut dyn RsResolveProcessorBase<AnyScopeEntry>,
    macro_path: &PsiNode<RsPath>,
) -> bool {
    let Some(info) = get_mod_info(db, scope) else {
        return false;
    };
    info.mod_data
        .process_macros(db, macro_path, processor, &info)
}

impl ModData {
    fn process_macros(
        &self,
        db: &RoverDb,
        macro_path: &PsiNode<RsPath>,
        processor: &mut dyn RsResolveProcessorBase<AnyScopeEntry>,
        info: &RsModInfo,
    ) -> bool {
        let is_qualified = macro_path.qualifier(db).is_some();
        let is_attr_or_derive = macro_path
            .parent(db)
            .is_some_and(|parent| parent.cast::<RsMetaItem>().is_some());

        // Resolve order for unqualified macros:
        // - textual macros in the same mod
        // - scoped macros (imported by `use`)
        // - textual macros
        let stop = self.process_scoped_macros(db, processor, info, &|name| {
            let is_legacy_macro_declared_in_same_mod = !is_qualified
                && self.legacy_macros.read().get(name).is_some_and(|macros| {
                    macros.iter().any(|it| {
                        (!is_attr_or_derive || matches!(it, MacroDefInfo::Proc(_)))
                            && it.path().parent() == self.path
                    })
                });
            !is_legacy_macro_declared_in_same_mod
        });
        if stop {
            return true;
        }

        if !is_qualified {
            let macro_index =
                info.get_macro_index(db, &AnyRsElement::Path(macro_path.clone()), &info.crate_);
            let legacy_macros = t_map_entries_with_names(
                &self.legacy_macros.read(),
                processor.names(),
                <[MacroDefInfo]>::to_vec,
            );
            for (name, macro_infos) in legacy_macros {
                let macro_info = if is_attr_or_derive {
                    macro_infos
                        .iter()
                        .rev()
                        .find(|it| matches!(it, MacroDefInfo::Proc(_)))
                        .cloned()
                } else {
                    filter_macros_by_index(&macro_infos, macro_index.as_ref())
                };
                let Some(macro_info) = macro_info else {
                    continue;
                };
                let vis_item = VisItem::new(
                    macro_info.path().clone(),
                    Visibility::Public,
                    false,
                    false,
                    true,
                );
                let Some(macro_containing_scope) =
                    single(vis_item.containing_mod().to_scope(db, info).into_iter())
                else {
                    continue;
                };
                let Some(macro_) =
                    macro_info.legacy_macro_to_psi(db, &macro_containing_scope, info)
                else {
                    continue;
                };
                if processor.process_simple(&name, MACROS, macro_) {
                    return true;
                }
            }

            if !self.is_hanging() {
                let prelude = info.def_map.prelude.read().clone();
                if let Some(prelude) = prelude
                    && prelude.process_scoped_macros(db, processor, info, &|_| true)
                {
                    return true;
                }
            }
        }

        false
    }

    fn process_scoped_macros(
        &self,
        db: &RoverDb,
        processor: &mut dyn RsResolveProcessorBase<AnyScopeEntry>,
        info: &RsModInfo,
        filter: &dyn Fn(&str) -> bool,
    ) -> bool {
        let entries =
            t_map_entries_with_names(&self.visible_items.read(), processor.names(), |it| it);
        for (name, per_ns) in entries {
            for vis_item in &per_ns.macros {
                if !filter(&name) {
                    continue;
                }
                let Some(macro_) = vis_item.scoped_macro_to_psi_rs_mod_info(db, info) else {
                    continue;
                };
                let visibility_filter = vis_item.visibility.create_filter();
                if processor.process_with_visibility(&name, macro_, MACROS, visibility_filter) {
                    return true;
                }
            }
        }
        false
    }
}

fn filter_macros_by_index(
    macro_infos: &[MacroDefInfo],
    macro_index: Option<&MacroIndex>,
) -> Option<MacroDefInfo> {
    match macro_index {
        Some(macro_index) => macro_infos.get_last_before(macro_index),
        // This is kind of an error, can choose anything here
        None => macro_infos.last().cloned(),
    }
}

pub trait FacadeResolveRsPossibleMacroCallExt {
    fn resolve_to_macro_using_new_resolve(&self, db: &RoverDb) -> Option<AnyRsNamedElement>;
}

impl FacadeResolveRsPossibleMacroCallExt for AnyRsPossibleMacroCall {
    fn resolve_to_macro_using_new_resolve(&self, db: &RoverDb) -> Option<AnyRsNamedElement> {
        let (def_info, info) = resolve_to_macro_info(db, self)?;
        let vis_item = VisItem::new(
            def_info.path().clone(),
            Visibility::Public,
            false,
            false,
            true,
        );
        vis_item.scoped_macro_to_psi_rs_mod_info(db, &info)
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
        let (def, _) = resolve_to_macro_info(db, &AnyRsPossibleMacroCall::MacroCall(self.clone()))
            .ok_or(ResolveMacroWithoutPsiError::Unresolved)?;
        RsMacroDataWithHash::from_def_info(&def, false)
    }

    fn resolve_to_macro_and_get_containing_crate(&self, db: &RoverDb) -> Option<CrateRef> {
        let (def, _) = resolve_to_macro_info(db, &AnyRsPossibleMacroCall::MacroCall(self.clone()))?;
        db.crate_graph().find_crate_by_id(db, def.crate_())
    }

    fn resolve_to_macro_and_process_local_inner_macros(
        &self,
        db: &RoverDb,
        processor: &mut dyn RsResolveProcessorBase<AnyScopeEntry>,
    ) -> Option<bool> {
        let (def, info) =
            resolve_to_macro_info(db, &AnyRsPossibleMacroCall::MacroCall(self.clone()))?;
        let MacroDefInfo::Decl(def) = def else {
            return None;
        };
        if !def.has_local_inner_macros {
            return None;
        }
        let def_map = db
            .def_map_service()
            .get_or_update_if_needed(db, def.crate_)?;
        let path = self.path(db)?;
        Some(def_map.root.process_macros(db, &path, processor, &info))
    }
}

fn resolve_to_macro_info(
    db: &RoverDb,
    call: &AnyRsPossibleMacroCall,
) -> Option<(MacroDefInfo, RsModInfo)> {
    let scope = call.context_strict::<AnyRsItemsOwner>(db)?;
    let info = get_nearest_ancestor_mod_info(db, &scope)?;
    let def = match call.possible_macro_call_kind() {
        RsPossibleMacroCallKind::MacroCall(call) => resolve_to_macro_def_info(db, &call, &info),
        RsPossibleMacroCallKind::MetaItem(meta) => meta
            .resolve_to_proc_macro_without_psi(db, true)
            .map(MacroDefInfo::Proc),
    }?;
    Some((def, info))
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
        let owner = self.owner(db)?.cast::<AnyRsAttrProcMacroOwner>()?;

        if !RsProcMacroPsiUtil::can_be_proc_macro_call(db, self) {
            return None;
        }
        // The nearest items owner rather than the containing module, so that macros imported
        // in a function body resolve
        let scope = owner.context_strict::<AnyRsItemsOwner>(db)?;
        let info = get_nearest_ancestor_mod_info(db, &scope)?;

        if check_is_macro_attr && !self.is_macro_call(db) {
            return None;
        }

        if !owner
            .context(db)
            .is_some_and(|context| context.exists_after_expansion(db))
        {
            return None;
        }

        let macro_path = path_segments_adjusted_for_attr_macro(db, &self.path(db)?)?;
        if let [name] = macro_path.as_slice() {
            let legacy_proc_macro = info
                .mod_data
                .legacy_macros
                .read()
                .get(name.as_str())
                .and_then(|macros| {
                    macros.iter().rev().find_map(|it| match it {
                        MacroDefInfo::Proc(def) => Some(def.clone()),
                        _ => None,
                    })
                });
            if legacy_proc_macro.is_some() {
                return legacy_proc_macro;
            }
        }
        // `with_invisible_items = false` because we expand only cfg-enabled macros
        let per_ns =
            info.def_map
                .resolve_path_fp(&info.mod_data, &macro_path, ResolveMode::Other, false);
        let def_item = single(per_ns.resolved_def.macros.iter())?;
        match info.def_map.get_macro_info(def_item)? {
            MacroDefInfo::Proc(def) => Some(def),
            MacroDefInfo::Decl(_) | MacroDefInfo::Decl2(_) => None,
        }
    }
}

fn resolve_to_macro_def_info(
    db: &RoverDb,
    call: &PsiNode<RsMacroCall>,
    containing_mod_info: &RsModInfo,
) -> Option<MacroDefInfo> {
    let resolved = RsResolveCache::get_instance(db).resolve_with_caching(
        db,
        call,
        ResolveCacheDependency::LocalAndRustStructure,
        |call| {
            let call_path = path_segments_adjusted(db, &call.path(db)?)?;
            let macro_index = containing_mod_info.get_macro_index(
                db,
                &AnyRsElement::MacroCall(call.clone()),
                &containing_mod_info.crate_,
            )?;
            containing_mod_info
                .def_map
                .resolve_macro_call_to_macro_def_info(
                    &containing_mod_info.mod_data,
                    &call_path,
                    &macro_index,
                )
                .filter(|it| match it {
                    MacroDefInfo::Proc(def) => def.proc_macro_kind == RsProcMacroKind::FunctionLike,
                    MacroDefInfo::Decl(_) | MacroDefInfo::Decl2(_) => true,
                })
        },
    );
    resolved.flatten()
}

/// The [`MacroIndex`] of an element (an item or a macro call) declared in `element_crate`.
fn get_macro_index_in_parent(
    db: &RoverDb,
    item: &PsiNode<RsNode>,
    parent: &PsiNode<RsNode>,
) -> i32 {
    let count = match (item.stub(db), parent.stub(db)) {
        (Some(item_stub), Some(parent_stub)) => parent_stub
            .children()
            .take_while(|child| child.id() != item_stub.id())
            .filter(|child| stub_has_macro_index(child.tree(), child.id()))
            .count(),
        _ => parent
            .syntax(db)
            .children()
            .map(|child| PsiNode::new(RsNode::from(child)))
            .take_while(|child| child != item)
            .filter(|child| child.has_macro_index())
            .count(),
    };
    i32::try_from(count).expect("invariant: the number of items in a scope fits in i32")
}

fn stub_has_macro_index(tree: &rover_db::stubs::StubTree, id: rover_base::ids::StubId) -> bool {
    RsStubNode::new(tree, id).is_some_and(|stub| stub.has_macro_index())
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
        let index = usize::try_from(macro_index_in_parent).ok()?;
        match self.stub(db) {
            Some(parent_stub) => parent_stub
                .children()
                .filter(|child| stub_has_macro_index(child.tree(), child.id()))
                .nth(index)?
                .psi(),
            None => self
                .syntax(db)
                .children()
                .map(|child| PsiNode::new(RsNode::from(child)))
                .filter(|child| child.has_macro_index())
                .nth(index),
        }
    }
}

fn path_segments(db: &RoverDb, path: &PsiNode<RsPath>) -> Option<Vec<SmolStr>> {
    let mut segments = Vec::new();
    let mut path = Some(path.clone());
    while let Some(current) = path {
        segments.push(current.reference_name(db)?);
        let qualifier = current.path(db);
        if qualifier.is_none() && current.has_colon_colon(db) {
            // `::crate_name::macro!()`
            segments.push(SmolStr::default());
        }
        path = qualifier;
    }
    segments.reverse();
    Some(segments)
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
    let segments = path_segments(db, path)?;

    let Some(AnyRsPossibleMacroCall::MacroCall(call_expanded_from)) =
        path.find_macro_call_expanded_from_non_recursive(db)
    else {
        return Some(segments);
    };
    let Some(info) = call_expanded_from
        .containing_mod(db)
        .and_then(|mod_| get_mod_info(db, &mod_.into()))
    else {
        return Some(segments);
    };
    let Some(def) = resolve_to_macro_def_info(db, &call_expanded_from, &info) else {
        return Some(segments);
    };
    let def_expanded_from_has_local_inner_macros =
        matches!(&def, MacroDefInfo::Decl(def) if def.has_local_inner_macros);
    if segments.len() == 1
        && !path.came_from_macro_call(db)
        && def_expanded_from_has_local_inner_macros
    {
        return Some(with_dollar_crate_prefix(def.crate_(), &segments));
    }
    if segments
        .first()
        .is_some_and(|it| it == MACRO_DOLLAR_CRATE_IDENTIFIER)
    {
        let Some(crate_) = path
            .resolve_dollar_crate_identifier(db)
            .and_then(|crate_| crate_.id())
        else {
            return Some(segments);
        };
        return Some(with_dollar_crate_prefix(crate_, &segments[1..]));
    }
    Some(segments)
}

/// Similar to `path_segments_adjusted`, but doesn't take into account
/// `#[macro_export(local_inner_macros)]`.
fn path_segments_adjusted_for_attr_macro(
    db: &RoverDb,
    path: &PsiNode<RsPath>,
) -> Option<Vec<SmolStr>> {
    let segments = path_segments(db, path)?;
    if segments
        .first()
        .is_some_and(|it| it == MACRO_DOLLAR_CRATE_IDENTIFIER)
    {
        let Some(crate_) = path
            .resolve_dollar_crate_identifier(db)
            .and_then(|crate_| crate_.id())
        else {
            return Some(segments);
        };
        return Some(with_dollar_crate_prefix(crate_, &segments[1..]));
    }
    Some(segments)
}

/// `IntellijRustDollarCrate::<crate>::<segments>`.
fn with_dollar_crate_prefix(crate_: CratePersistentId, segments: &[SmolStr]) -> Vec<SmolStr> {
    let mut result = Vec::with_capacity(segments.len() + 2);
    result.push(SmolStr::new_static(MACRO_DOLLAR_CRATE_IDENTIFIER));
    result.push(SmolStr::new(crate_.raw().to_string()));
    result.extend_from_slice(segments);
    result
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
        if let AnyRsElement::MetaItem(meta) = element {
            return self.get_meta_item_macro_index(db, meta, element_crate);
        }

        for (current, parent) in element.ancestor_pairs(db) {
            let expanded_or_included_from = AnyRsExpandedElement::from_psi_node(current.clone())
                .and_then(|current| current.expanded_or_included_from(db));
            let parent_index = if let Some(expanded_or_included_from) = expanded_or_included_from {
                let call = AnyRsElement::from_psi_node(expanded_or_included_from.psi())?;
                self.get_macro_index(db, &call, element_crate)
            } else if RsCodeFragment::from_psi_node(parent.clone()).is_some() {
                Some(MacroIndex::new(vec![i32::MAX]))
            } else if let Some(block) = parent.cast::<RsBlock>() {
                let Some(parent_data) = self
                    .data_psi_helper
                    .as_ref()
                    .and_then(|helper| helper.psi_to_data(db, &AnyRsItemsOwner::Block(block)))
                else {
                    continue;
                };
                Some(parent_data.macro_index.clone())
            } else if let Some(parent_mod) = AnyRsMod::from_psi_node(parent.clone()) {
                self.get_mod_data(db, &parent_mod, element_crate.id()?)
                    .map(|mod_data| mod_data.macro_index.clone())
            } else {
                continue;
            };
            let parent_index = parent_index?;
            let index_in_parent = get_macro_index_in_parent(db, &current, &parent);
            return Some(parent_index.append(index_in_parent));
        }
        None
    }

    fn get_meta_item_macro_index(
        &self,
        db: &RoverDb,
        meta: &PsiNode<RsMetaItem>,
        element_crate: &CrateRef,
    ) -> Option<MacroIndex> {
        let owner = meta.owner(db)?.cast::<AnyRsAttrProcMacroOwner>()?;
        let owner_index = self.get_macro_index(
            db,
            &AnyRsElement::from_psi_node(owner.psi())?,
            element_crate,
        )?;
        let attribute_stub = owner.attribute_stub(db);
        let attribute_stub = attribute_stub
            .as_ref()
            .and_then(|stub| stub.payload::<RsStubPayload>())
            .and_then(RsStubPayload::as_attribute_owner);
        let attrs = ProcMacroAttribute::get_proc_macro_attribute_without_resolve(
            db,
            &AttrProcMacroOwnerPsi(&owner),
            attribute_stub,
            Some(&*self.crate_),
            true,
            None,
            false,
        );
        for attr in attrs {
            match attr {
                ProcMacroAttribute::Derive { derives } => {
                    let index_if_derive = derives.iter().position(|derive| derive == meta)?;
                    let index_if_derive = i32::try_from(index_if_derive).ok()?;
                    return Some(owner_index.append(index_if_derive));
                }
                ProcMacroAttribute::Attr { attr, .. } => {
                    if attr == *meta {
                        return Some(owner_index);
                    }
                }
            }
        }
        None
    }

    fn get_mod_data(
        &self,
        db: &RoverDb,
        mod_: &AnyRsMod,
        mod_crate: CratePersistentId,
    ) -> Option<Arc<ModData>> {
        if let Some(mod_data) = self
            .data_psi_helper
            .as_ref()
            .and_then(|helper| helper.psi_to_data(db, &mod_.clone().into()))
        {
            return Some(mod_data);
        }
        self.def_map
            .get_def_map(mod_crate)?
            .get_mod_data_rs_mod(db, mod_)
    }

    fn find_mod_data(&self, path: &ModPath) -> Option<Arc<ModData>> {
        self.data_psi_helper
            .as_ref()
            .and_then(|helper| helper.find_mod_data(path))
            .or_else(|| self.def_map.get_mod_data(path, None))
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

/// An attribute procedural macro owner seen through the PSI/stub-agnostic interface of
/// [`ProcMacroAttribute::get_proc_macro_attribute_without_resolve`].
pub(crate) struct AttrProcMacroOwnerPsi<'a>(pub(crate) &'a AnyRsAttrProcMacroOwner);

impl RsAttributeOwnerPsiOrStub<PsiNode<RsMetaItem>> for AttrProcMacroOwnerPsi<'_> {
    fn raw_meta_items(&self, db: &RoverDb) -> impl Iterator<Item = PsiNode<RsMetaItem>> {
        RsDocAndAttributeOwner::raw_meta_items(self.0, db).into_iter()
    }

    fn raw_outer_meta_items(&self, db: &RoverDb) -> impl Iterator<Item = PsiNode<RsMetaItem>> {
        RsDocAndAttributeOwner::raw_outer_meta_items(self.0, db).into_iter()
    }

    fn containing_crate(&self, db: &RoverDb) -> CrateRef {
        RsElementExt::containing_crate(self.0, db)
    }
}

impl RsAttrProcMacroOwnerPsiOrStub<PsiNode<RsMetaItem>> for AttrProcMacroOwnerPsi<'_> {}

pub trait DataPsiHelper: Send + Sync {
    fn psi_to_data(&self, db: &RoverDb, scope: &AnyRsItemsOwner) -> Option<Arc<ModData>>;
    fn data_to_psi(&self, db: &RoverDb, data: &ModData) -> Option<AnyRsItemsOwner>;
    fn find_mod_data(&self, _path: &ModPath) -> Option<Arc<ModData>> {
        None
    }
}

/// See also `get_nearest_ancestor_mod_info`.
pub fn get_mod_info(db: &RoverDb, scope: &AnyRsItemsOwner) -> Option<RsModInfo> {
    if matches!(scope, AnyRsItemsOwner::Block(_)) {
        return db.cached(
            CacheKey::new(BLOCK_MOD_INFO, scope.node_key()),
            HANGING_MOD_INFO_DEPS,
            || get_hanging_mod_info(db, &original_or_self(db, scope)),
        );
    }
    let scope = original_or_self(db, scope);
    let Some(mod_) = AnyRsMod::from_psi_node(scope.psi()) else {
        return get_hanging_mod_info(db, &scope);
    };
    if let AnyRsMod::ModItem(mod_item) = &mod_ {
        if mod_item.mod_name(db).as_deref() == Some(TMP_MOD_NAME) {
            return get_tmp_mod_info(db, mod_item);
        }
        if is_local(db, &mod_) {
            return get_local_mod_info(db, &mod_);
        }
    }
    let crate_ = mod_.containing_crate(db);
    match CrateKind::of(&crate_) {
        CrateKind::CargoBased => {}
        CrateKind::Doctest(crate_) => return get_doctest_mod_info(db, &mod_, &crate_),
        CrateKind::FakeDetached(crate_) => return get_detached_mod_info(db, &mod_, &crate_),
        CrateKind::FakeInvalid => return None,
    }

    let def_map = get_def_map(db, &crate_)?;
    let mod_data = def_map.get_mod_data_rs_mod(db, &mod_)?;

    if is_mod_shadowed_by_other_mod(db, &mod_, &mod_data, &crate_) {
        let context_info = RsModInfo::new(def_map, mod_data.parent()?, crate_, None);
        return Some(get_hanging_mod_info_with_context_info(
            db,
            &scope,
            &context_info,
        ));
    }

    Some(RsModInfo::new(def_map, mod_data, crate_, None))
}

/// Whether `owner`, an item of a module, has an attribute procedural macro whose expansion
/// failed, so that the def map keeps the item unexpanded (see
/// [`CrateDefMap::failed_attr_macro_calls`]).
pub fn is_failed_attr_macro_call(db: &RoverDb, owner: &AnyRsAttrProcMacroOwner) -> bool {
    if !RsProcMacroPsiUtil::can_fall_back_attr_macro_to_original_item_rs_attr_proc_macro_owner(
        owner,
    ) {
        return false;
    }
    let key = CacheKey::new(FAILED_ATTR_MACRO_CALL, owner.node_key());
    let deps = rust_structure_or_any_psi_modification_tracker(db, owner);
    db.cached_preventing_recursion(key, deps, || {
        let Some(mod_) = owner.stub_parent(db).and_then(AnyRsMod::from_psi_node) else {
            return false;
        };
        let Some(info) = get_mod_info(db, &mod_.into()) else {
            return false;
        };
        if info.def_map.failed_attr_macro_calls.read().is_empty() {
            return false;
        }
        AnyRsElement::from_psi_node(owner.psi())
            .and_then(|element| info.get_macro_index(db, &element, &info.crate_))
            .is_some_and(|index| info.def_map.failed_attr_macro_calls.read().contains(&index))
    })
    .unwrap_or(false)
}

const FAILED_ATTR_MACRO_CALL: CacheNs = CacheNs::new("FAILED_ATTR_MACRO_CALL");

/// The implementation of a [`CrateRef`], IntelliJ-Rust's `is CargoBasedCrate`,
/// `is DoctestCrate`, etc.
enum CrateKind {
    CargoBased,
    Doctest(Arc<DoctestCrate>),
    FakeDetached(Arc<FakeDetachedCrate>),
    FakeInvalid,
}

impl CrateKind {
    /// The crate kinds are told apart by the properties their implementations fix: only
    /// `CargoBasedCrate` has a Cargo target, only fake crates are fake, and of those only
    /// `FakeDetachedCrate` has an id.
    fn of(crate_: &CrateRef) -> CrateKind {
        match (
            crate_.is_fake(),
            crate_.id().is_some(),
            crate_.cargo_target().is_some(),
        ) {
            (true, true, _) => {
                // SAFETY: `FakeDetachedCrate` is the only fake crate with an id, so the `Arc`
                // was created from an `Arc<FakeDetachedCrate>`.
                CrateKind::FakeDetached(unsafe {
                    Arc::from_raw(Arc::into_raw(crate_.clone()).cast::<FakeDetachedCrate>())
                })
            }
            (true, false, _) => CrateKind::FakeInvalid,
            (false, _, true) => CrateKind::CargoBased,
            (false, _, false) => {
                // SAFETY: `DoctestCrate` is the only crate that is neither fake nor has a Cargo
                // target, so the `Arc` was created from an `Arc<DoctestCrate>`.
                CrateKind::Doctest(unsafe {
                    Arc::from_raw(Arc::into_raw(crate_.clone()).cast::<DoctestCrate>())
                })
            }
        }
    }

    fn is_cargo_based(crate_: &CrateRef) -> bool {
        !crate_.is_fake() && crate_.cargo_target().is_some()
    }

    fn is_doctest(crate_: &CrateRef) -> bool {
        !crate_.is_fake() && crate_.cargo_target().is_none()
    }
}

fn get_def_map(db: &RoverDb, crate_: &CrateRef) -> Option<Arc<CrateDefMap>> {
    if CrateKind::is_doctest(crate_) {
        tracing::error!(target: RESOLVE_LOG, "doc test crates are not supported by CrateDefMap");
        return None;
    }
    let crate_id = crate_.id()?;
    let def_map = db.def_map_service().get_or_update_if_needed(db, crate_id);
    if def_map.is_none() {
        tracing::warn!(target: RESOLVE_LOG, "DefMap is null for {crate_:?} during resolve");
    }
    def_map
}

/// E.g. `fn func() { mod foo { ... } }`.
fn is_local(db: &RoverDb, mod_: &AnyRsMod) -> bool {
    mod_.ancestor_strict::<PsiNode<RsBlock>>(db).is_some()
}

/// "Shadowed by other mod" means that the [`ModData`] is not accessible from
/// [`CrateDefMap::root`] through [`ModData::child_modules`].
fn is_mod_shadowed_by_other_mod(
    db: &RoverDb,
    mod_: &AnyRsMod,
    mod_data: &ModData,
    crate_: &CrateRef,
) -> bool {
    match mod_ {
        AnyRsMod::File(_) => mod_data.is_shadowed_by_other_file(),
        AnyRsMod::ModItem(_) => {
            // Shadowed by other inline mod
            let is_deeply_enabled_by_cfg = mod_
                .containing_file(db)
                .and_then(|file| file.as_file().cloned())
                .is_some_and(|file| is_file_deeply_enabled_by_cfg(db, &file))
                && mod_.is_enabled_by_cfg_with_crate(db, crate_);
            is_deeply_enabled_by_cfg != mod_data.is_deeply_enabled_by_cfg()
        }
    }
}

/// Whether the module of `file` (or the module `file` is included into) is not disabled by
/// `#[cfg()]` attributes of itself and of its ancestors, IntelliJ-Rust's
/// `RsFile.isDeeplyEnabledByCfg`.
fn is_file_deeply_enabled_by_cfg(db: &RoverDb, file: &RsFile) -> bool {
    let RsFileBase::File(file) = file.original_file(db) else {
        return true;
    };
    if file.file_id().is_none() {
        // In-memory files: macro expansions inherit the data of the file of the macro call,
        // doctests the data of the file they are injected into
        let host_file = file
            .psi_node()
            .as_ast()
            .and_then(|root| match root.syntax().origin() {
                TreeOrigin::Doctest { host_file, .. } => Some(*host_file),
                TreeOrigin::MacroExpansion { call_tree, .. } => call_tree.file_id(),
                _ => None,
            })
            .and_then(|host_file| RsFile::from_file_id(db, host_file));
        return host_file.is_none_or(|host_file| is_file_deeply_enabled_by_cfg(db, &host_file));
    }
    // Macros are only expanded in cfg-enabled mods
    if file.is_macro_expansion_file(db) {
        return true;
    }
    find_file_inclusion_points_for(db, &file)
        .into_iter()
        .min_by_key(|point| point.mod_data.crate_)
        .is_none_or(|point| point.mod_data.is_deeply_enabled_by_cfg())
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

/// [`FacadeResolveMapExt::entries_with_names`] for the maps of [`ModData`]. The values are
/// converted with `to_owned` so that the map need not stay locked while they are processed.
fn t_map_entries_with_names<'a, S: THashMapValues, V>(
    map: &'a THashMapBase<SmolStr, S>,
    names: Option<&FxHashSet<SmolStr>>,
    to_owned: impl Fn(S::ValueRef<'a>) -> V,
) -> Vec<(SmolStr, V)> {
    match names {
        Some(names) if !names.is_empty() => names
            .iter()
            .filter_map(|name| Some((name.clone(), to_owned(map.get(name.as_str())?))))
            .collect(),
        _ => map
            .entries()
            .map(|(name, value)| (name.clone(), to_owned(value)))
            .collect(),
    }
}

/// The only element of `iter`, `None` if it has none or more than one.
fn single<T>(mut iter: impl Iterator<Item = T>) -> Option<T> {
    let first = iter.next()?;
    iter.next().is_none().then_some(first)
}

impl Visibility {
    /// Creates a filter which determines whether an item with `self` visibility is visible
    /// from a specific `RsMod`.
    fn create_filter(&self) -> VisibilityFilter {
        if let Some(in_mod) = self.in_mod()
            && !in_mod.is_hanging()
        {
            return VisibilityFilter::new(move |db, context| {
                let Some(mod_opened_in_editor) = context
                    .containing_mod_or_self(db)
                    .and_then(|mod_| get_mod_info(db, &mod_.into()))
                else {
                    return VisibilityStatus::Visible;
                };
                let visible = mod_opened_in_editor
                    .mod_data
                    .parents()
                    .any(|parent| Arc::ptr_eq(&parent, &in_mod));
                if visible {
                    VisibilityStatus::Visible
                } else {
                    VisibilityStatus::Invisible
                }
            });
        }
        // cfg-disabled items should resolve only from cfg-disabled modules
        if *self == Visibility::CfgDisabled {
            return VisibilityFilter::new(|db, context| {
                let Some(RsFileBase::File(file)) = context.containing_file(db) else {
                    return VisibilityStatus::Visible;
                };
                // Ignore doc test crates
                let crate_ = file.containing_crate(db);
                if !CrateKind::is_cargo_based(&crate_) {
                    return VisibilityStatus::Visible;
                }
                let is_deeply_enabled_by_cfg = context.is_enabled_by_cfg_with_crate(db, &crate_)
                    && is_file_deeply_enabled_by_cfg(db, &file);
                if is_deeply_enabled_by_cfg {
                    VisibilityStatus::CfgDisabled
                } else {
                    VisibilityStatus::Visible
                }
            });
        }
        VisibilityFilter::new(|_, _| VisibilityStatus::Visible)
    }
}

impl VisItem {
    fn scoped_macro_to_psi_rs_mod_info(
        &self,
        db: &RoverDb,
        info: &RsModInfo,
    ) -> Option<AnyRsNamedElement> {
        let containing_scope = single(self.containing_mod().to_scope(db, info).into_iter())?;
        self.scoped_macro_to_psi_rs_items_owner(db, &containing_scope)
    }

    fn scoped_macro_to_psi_rs_items_owner(
        &self,
        db: &RoverDb,
        containing_scope: &AnyRsItemsOwner,
    ) -> Option<AnyRsNamedElement> {
        let items = containing_scope.expanded_items_cached(db);
        let name = self.name();
        let legacy_macros: Vec<_> = items
            .legacy_macros
            .iter()
            .filter(|it| {
                it.name(db).as_ref() == Some(name) && matches_is_enabled_by_cfg(db, *it, self)
            })
            .cloned()
            .collect();
        if !legacy_macros.is_empty() {
            return Some(legacy_macros.single_public_or_first(db).into());
        }

        if !KNOWN_DERIVABLE_TRAITS.contains_key(name.as_str())
            || containing_scope.containing_crate(db).origin() != PackageOrigin::Stdlib
        {
            let macro2 = items.named.get(name).and_then(|items| {
                single(items.iter().filter(|it| {
                    matches!(it, AnyRsItemElement::Macro2(_))
                        && matches_is_enabled_by_cfg(db, *it, self)
                }))
            });
            if let Some(AnyRsItemElement::Macro2(macro2)) = macro2 {
                return Some(macro2.clone().into());
            }
        }

        single(
            items
                .named
                .values()
                .flatten()
                .filter_map(|it| match it {
                    AnyRsItemElement::Function(function) => Some(function),
                    _ => None,
                })
                .filter(|function| {
                    function.is_proc_macro_def(db)
                        && function.proc_macro_name(db).as_ref() == Some(name)
                        && matches_is_enabled_by_cfg(db, *function, self)
                }),
        )
        .map(|function| function.clone().into())
    }

    pub fn to_psi(&self, db: &RoverDb, info: &RsModInfo, ns: Namespace) -> Vec<AnyRsNamedElement> {
        if self.is_mod_or_enum {
            return self.path.to_rs_mod_or_enum(db, info);
        }

        let Some(containing_mod_data) = info.find_mod_data(&self.containing_mod()) else {
            return Vec::new();
        };
        let name = self.name();
        if containing_mod_data.is_enum {
            containing_mod_data
                .to_rs_enum(db, info)
                .iter()
                .flat_map(|containing_enum| containing_enum.variants(db))
                .filter(|variant| {
                    variant.name(db).as_ref() == Some(name)
                        && ENUM_VARIANT_NS.contains_ns(ns)
                        && matches_is_enabled_by_cfg(db, variant, self)
                })
                .map(AnyRsNamedElement::EnumVariant)
                .collect()
        } else {
            containing_mod_data
                .to_scope(db, info)
                .iter()
                .flat_map(|containing_mod| {
                    if ns == Namespace::Macros {
                        self.scoped_macro_to_psi_rs_items_owner(db, containing_mod)
                            .into_iter()
                            .collect()
                    } else {
                        get_expanded_items_with_name::<AnyRsNamedElement>(db, containing_mod, name)
                            .into_iter()
                            .filter(|it| {
                                it.namespaces(db).contains_ns(ns)
                                    && matches_is_enabled_by_cfg(db, it, self)
                            })
                            .collect::<Vec<_>>()
                    }
                })
                .collect()
        }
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
        let items = containing_scope.expanded_items_cached(db);
        match self {
            MacroDefInfo::Decl(def) => {
                let crate_ = db.crate_graph().find_crate_by_id(db, def.crate_)?;
                single(items.legacy_macros.iter().filter(|it| {
                    // Note that if macro indices are equal, the result macro is cfg-enabled since
                    // cfg-enabled and cfg-disabled macros have different macro indices
                    info.get_macro_index(db, &AnyRsElement::Macro((*it).clone()), &crate_)
                        .is_some_and(|def_index| def_index == def.macro_index)
                }))
                .map(|it| it.clone().into())
            }
            MacroDefInfo::Proc(def) => items
                .named
                .get(def.path.name())?
                .iter()
                .find(|it| matches!(it, AnyRsItemElement::Function(_)))
                .map(|it| it.clone().into()),
            MacroDefInfo::Decl2(def) => items
                .named
                .get(def.path.name())?
                .iter()
                .find(|it| matches!(it, AnyRsItemElement::Macro2(_)))
                .map(|it| it.clone().into()),
        }
    }
}

fn matches_is_enabled_by_cfg(db: &RoverDb, item_psi: &impl PsiElement, item: &VisItem) -> bool {
    if item.is_enabled_by_cfg() {
        item_psi.is_enabled_by_cfg(db)
    } else {
        // If inside a cfg-disabled module we have an import to a cfg-enabled item, then this
        // item will be imported with `CfgDisabled` visibility
        true
    }
}

impl ModPath {
    fn to_scope(&self, db: &RoverDb, info: &RsModInfo) -> Vec<AnyRsItemsOwner> {
        match info.find_mod_data(self) {
            Some(mod_data) if !mod_data.is_enum => mod_data.to_scope(db, info),
            _ => Vec::new(),
        }
    }

    /// The `RsMod`s or `RsEnumItem`s of the path.
    fn to_rs_mod_or_enum(&self, db: &RoverDb, info: &RsModInfo) -> Vec<AnyRsNamedElement> {
        let Some(mod_data) = info.find_mod_data(self) else {
            return Vec::new();
        };
        if mod_data.is_enum {
            mod_data
                .to_rs_enum(db, info)
                .into_iter()
                .map(AnyRsNamedElement::EnumItem)
                .collect()
        } else {
            mod_data
                .to_rs_mod_rs_mod_info(db, info)
                .into_iter()
                .map(|mod_| match mod_ {
                    AnyRsMod::File(file) => AnyRsNamedElement::File(file),
                    AnyRsMod::ModItem(mod_item) => AnyRsNamedElement::ModItem(mod_item),
                })
                .collect()
        }
    }
}

impl ModData {
    fn to_rs_enum(&self, db: &RoverDb, info: &RsModInfo) -> Vec<PsiNode<RsEnumItem>> {
        if !self.is_enum {
            return Vec::new();
        }
        let Some(parent) = self.parent() else {
            return Vec::new();
        };
        let vis_item = self.as_vis_item();
        parent
            .to_scope(db, info)
            .iter()
            .flat_map(|containing_scope| {
                get_expanded_items_with_name::<PsiNode<RsEnumItem>>(
                    db,
                    containing_scope,
                    self.name(),
                )
            })
            .filter(|it| matches_is_enabled_by_cfg(db, it, &vis_item))
            .collect()
    }

    pub fn to_rs_mod_rs_mod_info(&self, db: &RoverDb, info: &RsModInfo) -> Vec<AnyRsMod> {
        self.to_scope(db, info)
            .into_iter()
            .filter_map(|scope| AnyRsMod::from_psi_node(scope.psi()))
            .collect()
    }

    pub fn to_scope(&self, db: &RoverDb, info: &RsModInfo) -> Vec<AnyRsItemsOwner> {
        if let Some(scope) = info
            .data_psi_helper
            .as_ref()
            .and_then(|helper| helper.data_to_psi(db, self))
        {
            return vec![scope];
        }
        self.to_rs_mod(db).into_iter().map(Into::into).collect()
    }

    pub fn to_rs_mod(&self, db: &RoverDb) -> Vec<AnyRsMod> {
        let mods = self.to_rs_mod_nullable(db);
        if mods.is_empty() {
            tracing::warn!(target: RESOLVE_LOG, "Can't find RsMod for {self}");
        }
        mods
    }

    fn to_rs_mod_nullable(&self, db: &RoverDb) -> Vec<AnyRsMod> {
        if self.is_enum {
            return Vec::new();
        }
        let Some(file) = self
            .file_id
            .and_then(|file_id| RsFile::from_file_id(db, file_id))
        else {
            return Vec::new();
        };
        if self.is_rs_file() {
            return vec![file.into()];
        }

        let vis_item = self.as_vis_item();
        self.file_relative_path.split("::").skip(1).fold(
            vec![AnyRsMod::from(file)],
            |mods, segment| {
                mods.into_iter()
                    .flat_map(|mod_| {
                        get_expanded_items_with_name::<PsiNode<RsModItem>>(
                            db,
                            &mod_.into(),
                            segment,
                        )
                    })
                    .filter(|it| matches_is_enabled_by_cfg(db, it, &vis_item))
                    .map(AnyRsMod::ModItem)
                    .collect()
            },
        )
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
    owner
        .expanded_items_cached(db)
        .named
        .get(name)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| T::from_psi_node(item.psi()))
                .collect()
        })
        .unwrap_or_default()
}

const BLOCK_MOD_INFO: CacheNs = CacheNs::new("BLOCK_MOD_INFO");

const PACKAGE_CRATES: CacheNs = CacheNs::new("PACKAGE_CRATES");

/// The crates of the targets of the package `file_id` belongs to, `None` if it belongs to no
/// package.
fn package_crates(db: &RoverDb, file_id: FileId) -> Option<Arc<[CratePersistentId]>> {
    let key = CacheKey::project(PACKAGE_CRATES).with_discriminator(u64::from(file_id.0));
    db.cached(key, Deps::CARGO, || {
        let pkg = db
            .cargo_projects()
            .zip(db.file_path(file_id))
            .and_then(|(cargo_projects, path)| cargo_projects.find_package_for_file(&path))?;
        let crate_graph = db.crate_graph();
        Some(
            pkg.targets()
                .filter_map(|target| db.vfs().file_id(&target.crate_root()))
                .filter_map(|crate_root| crate_graph.find_crate_by_root_mod(db, crate_root)?.id())
                .collect(),
        )
    })
}

pub fn find_file_inclusion_points_for(db: &RoverDb, file: &RsFile) -> Vec<FileInclusionPoint> {
    let def_map_service = db.def_map_service();
    let Some(file_id) = file.file_id() else {
        return Vec::new();
    };

    if !def_map_service.are_all_def_maps_up_to_date(db) {
        // Ensure def maps are up-to-date (`find_crates` may return an old crate if def maps
        // haven't updated)
        match package_crates(db, file_id) {
            Some(crate_ids) => {
                def_map_service.get_or_update_if_needed_list(db, &crate_ids);
            }
            None => {
                // A file outside a cargo package can still be included by an `include!()`
                // macro or `#[path = ]` attribute
                NameResolutionTestmarks::UPDATE_DEF_MAPS_FOR_ALL_CRATES_WHEN_FINDING_MOD_DATA.hit();
                def_map_service.update_def_map_for_all_crates(db, true);
            }
        }
    }

    let raw_list: Vec<FileInclusionPoint> = def_map_service
        .find_crates(file)
        .into_iter()
        .filter_map(|crate_id| {
            let def_map = def_map_service.get_or_update_if_needed(db, crate_id)?;
            let file_info = def_map.file_infos.read().get(&file_id).cloned()?;
            Some(FileInclusionPoint {
                def_map,
                mod_data: file_info.mod_data,
                include_macro_index: file_info.include_macro_index,
            })
        })
        .collect();

    if raw_list.len() == 1 {
        return raw_list;
    }
    let enabled: Vec<FileInclusionPoint> = raw_list
        .iter()
        .filter(|it| it.mod_data.is_deeply_enabled_by_cfg())
        .cloned()
        .collect();
    if enabled.is_empty() {
        raw_list
    } else {
        enabled
    }
}

#[derive(Debug, Clone)]
pub struct FileInclusionPoint {
    pub def_map: Arc<CrateDefMap>,
    pub mod_data: Arc<ModData>,
    /// Non-`None` if the file is included via `include!` macro.
    pub include_macro_index: Option<MacroIndex>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_requires_exactly_one_element() {
        assert_eq!(single(std::iter::empty::<i32>()), None);
        assert_eq!(single([1].into_iter()), Some(1));
        assert_eq!(single([1, 2].into_iter()), None);
    }

    #[test]
    fn entries_with_names_filters_by_names() {
        let mut map = FxHashMap::default();
        map.insert(SmolStr::new("a"), 1);
        map.insert(SmolStr::new("b"), 2);

        let mut all = map.entries_with_names(None);
        all.sort();
        assert_eq!(all, [(SmolStr::new("a"), 1), (SmolStr::new("b"), 2)]);

        let empty = FxHashSet::default();
        assert_eq!(map.entries_with_names(Some(&empty)).len(), 2);

        let names: FxHashSet<SmolStr> =
            [SmolStr::new("b"), SmolStr::new("c")].into_iter().collect();
        assert_eq!(
            map.entries_with_names(Some(&names)),
            [(SmolStr::new("b"), 2)]
        );
    }

    #[test]
    fn dollar_crate_prefix() {
        let segments = with_dollar_crate_prefix(CratePersistentId(42), &[SmolStr::new("foo")]);
        assert_eq!(segments, [MACRO_DOLLAR_CRATE_IDENTIFIER, "42", "foo"]);
    }
}
