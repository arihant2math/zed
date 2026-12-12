//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/lints/RsPathUsageAnalysis.kt

use std::sync::Arc;

use rover_core::crate_::CrateRef;
use rover_core::macros::builtin::format_parser::{format_macro_captures, resolve_format_capture};
use rover_core::macros::decl::MACRO_DOLLAR_CRATE_IDENTIFIER;
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{
    AnyRsAttrProcMacroOwner, AnyRsDocAndAttributeOwner, CfgUtilsExt as _,
    RsAttrProcMacroOwner as _, RsDocAndAttributeOwnerExt as _, RsElementExt as _, RsItemsOwner,
    RsPathExt as _, RsReferenceElement, RsReferenceElementBase, RsUseSpeckExt as _,
};
use rover_core::psi::openapiext::{TreeStatus, process_elements_with_macros};
use rover_core::psi::rs_psi_manager::rust_structure_or_any_psi_modification_tracker;
use rover_core::types::extensions::ExtensionsPsiElementExt as _;
use rover_core::types::infer::{RsInferenceData as _, type_inference::ResolvedPathKind};
use rover_db::{CacheKey, CacheNs, Deps, Relocate, RoverDb, TreeRelocation};
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsMacroCall, RsMethodCall, RsPatIdent, RsPath, RsPathExpr, RsTraitItem, RsUseSpeck,
};
use rover_syntax::token_type::RS_ITEMS;
use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;

/// The paths and methods used in the items owner (module or block), by name, used to find
/// unused imports.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PathUsageMap {
    pub path_usages: FxHashMap<SmolStr, FxHashSet<AnyRsElement>>,
    pub unresolved_paths: FxHashSet<SmolStr>,

    pub trait_usages: FxHashSet<PsiNode<RsTraitItem>>,
    pub unresolved_methods: FxHashSet<SmolStr>,
}

/// The [`PathUsageMap`] being collected.
pub type PathUsageMapMutable = PathUsageMap;

impl PathUsageMap {
    pub fn record_path(&mut self, name: SmolStr, items: Vec<AnyRsElement>) {
        if items.is_empty() {
            self.unresolved_paths.insert(name);
        } else {
            self.path_usages.entry(name).or_default().extend(items);
        }
    }

    pub fn record_method(&mut self, method_name: SmolStr, traits: FxHashSet<PsiNode<RsTraitItem>>) {
        if traits.is_empty() {
            self.unresolved_methods.insert(method_name);
        } else {
            self.trait_usages.extend(traits);
        }
    }

    fn extend(&mut self, other: &PathUsageMap) {
        for (name, items) in &other.path_usages {
            self.path_usages
                .entry(name.clone())
                .or_default()
                .extend(items.iter().cloned());
        }
        self.unresolved_paths
            .extend(other.unresolved_paths.iter().cloned());
        self.trait_usages.extend(other.trait_usages.iter().cloned());
        self.unresolved_methods
            .extend(other.unresolved_methods.iter().cloned());
    }
}

impl Relocate for PathUsageMap {
    fn relocate(&self, relocation: &TreeRelocation) -> Option<PathUsageMap> {
        Some(PathUsageMap {
            path_usages: self.path_usages.relocate(relocation)?,
            unresolved_paths: self.unresolved_paths.clone(),
            trait_usages: self.trait_usages.relocate(relocation)?,
            unresolved_methods: self.unresolved_methods.clone(),
        })
    }
}

const PATH_USAGE_KEY: CacheNs = CacheNs::new("PATH_USAGE_KEY");

pub trait RsPathUsageAnalysisExt {
    fn path_usage(&self, db: &RoverDb) -> Arc<PathUsageMap>;
}

impl<T: RsItemsOwner> RsPathUsageAnalysisExt for T {
    fn path_usage(&self, db: &RoverDb) -> Arc<PathUsageMap> {
        db.cached(
            CacheKey::new(PATH_USAGE_KEY, self.node_key()),
            Deps::PSI_ANY,
            || Arc::new(calculate_path_usages(db, self)),
        )
    }
}

const ITEM_PATH_USAGE_KEY: CacheNs = CacheNs::new("org.rust.lints.ITEM_PATH_USAGE");

fn calculate_path_usages(db: &RoverDb, owner: &impl RsItemsOwner) -> PathUsageMap {
    let mut usage = PathUsageMapMutable::default();

    let crate_ = owner.containing_crate(db);
    if !owner.exists_after_expansion_with_crate(db, Some(&crate_)) {
        return usage;
    }

    let root = owner.psi();
    if !is_collected_by_items(db, &root) {
        handle_subtree(db, &root, &root, &mut usage, &crate_);
        return usage;
    }
    if !is_skipped(db, &root, &crate_) {
        handle_element(db, &root, &mut usage);
        handle_items(db, &root, &root, &mut usage, &crate_);
    }
    usage
}

/// Collects the usages in the children of `parent`, the module `root` or an item of it whose
/// members are walked one by one, item by item: the usages of every item are cached until
/// the Rust structure changes or an edit touches the item. The result is the same as the one
/// of a walk of `parent`.
fn handle_items(
    db: &RoverDb,
    root: &PsiNode<RsNode>,
    parent: &PsiNode<RsNode>,
    usage: &mut PathUsageMapMutable,
    crate_: &CrateRef,
) {
    for child in parent.syntax(db).children() {
        let child = PsiNode::new(RsNode::from(child));
        if has_members(db, &child) {
            if !is_skipped(db, &child, crate_) {
                handle_element(db, &child, usage);
                handle_items(db, root, &child, usage, crate_);
            }
        } else if is_cached_item(&child) {
            let deps = rust_structure_or_any_psi_modification_tracker(db, &child) | Deps::CARGO;
            let key = CacheKey::new(ITEM_PATH_USAGE_KEY, child.node_key());
            let item_usage = db.cached_relocatable(key, deps, || {
                let mut item_usage = PathUsageMapMutable::default();
                handle_subtree(db, root, &child, &mut item_usage, crate_);
                Arc::new(item_usage)
            });
            usage.extend(&item_usage);
        } else {
            handle_subtree(db, root, &child, usage, crate_);
        }
    }
}

/// Whether the usages of a module are collected item by item, which is the same as walking
/// the module unless an attribute macro expands the module.
fn is_collected_by_items(db: &RoverDb, root: &PsiNode<RsNode>) -> bool {
    root.tree_id().is_physical()
        && matches!(root.kind(), SyntaxKind::FILE | SyntaxKind::MOD_ITEM)
        && !is_attribute_macro_call(db, root)
}

/// Whether the members of `element` are walked one by one: those of the extern blocks and
/// the member lists of impls and traits, unless an attribute macro expands the item.
fn has_members(db: &RoverDb, element: &PsiNode<RsNode>) -> bool {
    match element.kind() {
        SyntaxKind::MEMBERS => true,
        SyntaxKind::FOREIGN_MOD_ITEM | SyntaxKind::IMPL_ITEM | SyntaxKind::TRAIT_ITEM => {
            !is_attribute_macro_call(db, element)
        }
        _ => false,
    }
}

fn is_attribute_macro_call(db: &RoverDb, element: &PsiNode<RsNode>) -> bool {
    AnyRsAttrProcMacroOwner::from_psi_node(element.clone())
        .is_some_and(|owner| owner.proc_macro_attribute_with_derives(db).is_some())
}

/// Whether the usages of the item `element` are cached: nested modules are not walked.
fn is_cached_item(element: &PsiNode<RsNode>) -> bool {
    let kind = element.kind();
    kind != SyntaxKind::MOD_ITEM
        && (RS_ITEMS.contains(kind.raw()) || kind == SyntaxKind::MACRO_CALL)
}

fn is_skipped(db: &RoverDb, element: &PsiNode<RsNode>, crate_: &CrateRef) -> bool {
    AnyRsDocAndAttributeOwner::from_psi_node(element.clone())
        .is_some_and(|owner| !owner.exists_after_expansion_self_with_crate(db, Some(crate_)))
}

/// Collects the usages in `start`, the items owner `root` or an element of it.
fn handle_subtree(
    db: &RoverDb,
    root: &PsiNode<RsNode>,
    start: &PsiNode<RsNode>,
    usage: &mut PathUsageMapMutable,
    crate_: &CrateRef,
) {
    process_elements_with_macros(db, start, |element: &PsiNode<RsNode>| {
        if is_skipped(db, element, crate_)
            || (element.kind() == SyntaxKind::MOD_ITEM && element != root)
        {
            return TreeStatus::SkipChildren;
        }
        handle_element(db, element, usage);
        TreeStatus::VisitChildren
    });
}

fn handle_element(db: &RoverDb, element: &PsiNode<RsNode>, usage: &mut PathUsageMapMutable) {
    match element.kind() {
        SyntaxKind::PAT_IDENT => {
            let Some(pat_binding) = element
                .cast::<RsPatIdent>()
                .and_then(|pat_ident| pat_ident.syntax_node(db).pat_binding())
                .map(PsiNode::new)
            else {
                return;
            };
            let Some(name) = pat_binding.reference_name(db) else {
                return;
            };
            let targets = pat_binding
                .reference(db)
                .map(|reference| reference.multi_resolve(db))
                .unwrap_or_default();
            // if `targets` is empty, there is no way to distinguish "unresolved reference" and "usual pat ident"
            if !targets.is_empty() {
                usage.record_path(name, targets);
            }
        }
        SyntaxKind::PATH => {
            let Some(path) = element.cast::<RsPath>() else {
                return;
            };
            let Some(name) = RsReferenceElementBase::reference_name(&path, db) else {
                return;
            };
            if path.qualifier(db).is_some() || path.type_qual(db).is_some() {
                let required_traits =
                    get_associated_item_required_traits(db, &path).unwrap_or_default();
                usage.record_method(name, required_traits);
            } else {
                let use_speck = path.ancestor_strict::<PsiNode<RsUseSpeck>>(db);
                if use_speck.is_none_or(|use_speck| is_top_level(db, &use_speck)) {
                    if IGNORED_USE_PATHS.contains(&name.as_str()) {
                        return;
                    }
                    let targets = RsReferenceElement::reference(&path, db)
                        .map(|reference| reference.multi_resolve(db))
                        .unwrap_or_default();
                    usage.record_path(name, targets);
                }
            }
        }
        SyntaxKind::MACRO_CALL => {
            let Some(call) = element.cast::<RsMacroCall>() else {
                return;
            };
            let Some((literal, captures)) = format_macro_captures(db, &call) else {
                return;
            };
            for capture in captures {
                let targets = resolve_format_capture(db, &literal, &capture.name)
                    .into_iter()
                    .collect();
                usage.record_path(capture.name, targets);
            }
        }
        SyntaxKind::METHOD_CALL => {
            let Some(call) = element.cast::<RsMethodCall>() else {
                return;
            };
            let Some(name) = call.reference_name(db) else {
                return;
            };
            let required_traits = get_method_required_traits(db, &call).unwrap_or_default();
            usage.record_method(name, required_traits);
        }
        _ => {}
    }
}

const IGNORED_USE_PATHS: [&str; 4] = ["crate", MACRO_DOLLAR_CRATE_IDENTIFIER, "self", "super"];

/// The traits whose methods `call` resolves to; `None` if the method call is not inferred.
fn get_method_required_traits(
    db: &RoverDb,
    call: &PsiNode<RsMethodCall>,
) -> Option<FxHashSet<PsiNode<RsTraitItem>>> {
    let result = call.inference(db)?.get_resolved_method(call);
    Some(
        result
            .iter()
            .filter_map(|variant| variant.source.implemented_trait(db))
            .map(|implemented_trait| implemented_trait.element)
            .collect(),
    )
}

/// The traits whose associated items the path expression of `path` resolves to; `None` if the
/// path is not a path expression or is not inferred.
fn get_associated_item_required_traits(
    db: &RoverDb,
    path: &PsiNode<RsPath>,
) -> Option<FxHashSet<PsiNode<RsTraitItem>>> {
    let parent = path.parent(db)?.cast::<RsPathExpr>()?;
    let resolved = path.inference(db)?.get_resolved_path(&parent);
    Some(
        resolved
            .iter()
            .filter_map(|resolved| match &resolved.kind {
                ResolvedPathKind::AssocItem { source, .. } => source.implemented_trait(db),
                ResolvedPathKind::Item { .. } => None,
            })
            .map(|implemented_trait| implemented_trait.element)
            .collect(),
    )
}

/// We should collect paths only from relative use specks, that is top-level use specks
/// without `::`. E.g. we shouldn't collect such paths: `use ::{foo, bar}`.
fn is_top_level(db: &RoverDb, use_speck: &PsiNode<RsUseSpeck>) -> bool {
    (use_speck.path(db).is_some() || !use_speck.has_colon_colon(db))
        && use_speck
            .ancestor_strict::<PsiNode<RsUseSpeck>>(db)
            .is_none_or(|parent| is_top_level(db, &parent))
}
