//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/lints/RsUnusedImportInspection.kt

use rover_base::bundle::RsBundle;
use rover_base::openapiext::is_unit_test_mode;
use rover_base::text::TextSize;
use rover_core::crate_::CrateExt;
use rover_core::injected::rs_doctest_language_injector::RsDoctestLanguageInjectorRsElementExt;
use rover_core::macros::proc::ProcMacroApplicationService;
use rover_core::macros::rs_expanded_element::{
    RsExpandedElementPsiElementExt, RsExpandedElementSyntaxTokenExt,
};
use rover_core::psi::attr_cache::AttrCache;
use rover_core::psi::element::{
    AnyRsElement, AnyRsMod, AnyRsNamedElement, FromPsiNode, PsiElement, PsiNode, RsElement, RsNode,
};
use rover_core::psi::ext::{
    AnyRsItemsOwner, CfgUtilsExt, PathResolveStatus, RsElementExt, RsMod, RsModExt, RsNamedElement,
    RsPathExt, RsReferenceElement, RsReferenceElementBase, RsTraitOrImplExt, RsUseSpeckExt,
    RsVisibility, RsVisible,
};
use rover_core::psi::rs_psi_impl_util::{RsPsiImplUtil, SearchScope};
use rover_core::resolve::ref_::RsReference;
use rover_core::resolve2::{DefMapServiceExt, FacadeMetaInfoRsModExt, NamedItem};
use rover_db::files::FileKind;
use rover_db::{GlobalSearchScope, RoverDb};
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{self, RsTraitItem, RsUseItem, RsUseSpeck};
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use rustc_hash::FxHashSet;

use crate::fixes::optimize_imports_fix::OptimizeImportsFix;
use crate::fixes::remove_import_fix::RemoveImportFix;
use crate::framework::action::LocalQuickFix;
use crate::framework::annotator::{InspectionProfile, RsProblemsHolder};
use crate::inspections::RsLocalInspectionTool;
use crate::inspections::lints::rs_lint::RsLint;
use crate::inspections::lints::rs_lint_highlighting_type::RsLintHighlightingType;
use crate::inspections::lints::rs_lint_inspection::{RsLintInspection, node_of};
use crate::inspections::lints::rs_lint_level::RsLintLevel;
use crate::inspections::lints::rs_path_usage_analysis::{PathUsageMap, RsPathUsageAnalysisExt};

/// Reports imports that are not used in their module or block, nor through a glob import in a
/// module where they are visible (`unused_imports`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RsUnusedImportInspection {
    /// It's common to include more imports than needed in doctest sample code.
    pub ignore_doctest: bool,
    /// Without procedural macros expanded, the usages of imports in their expansions are not
    /// seen.
    pub enable_only_if_proc_macros_enabled: bool,
}

impl Default for RsUnusedImportInspection {
    fn default() -> RsUnusedImportInspection {
        RsUnusedImportInspection {
            ignore_doctest: true,
            enable_only_if_proc_macros_enabled: true,
        }
    }
}

impl RsUnusedImportInspection {
    pub const SHORT_NAME: &'static str = "RsUnusedImport";

    /// Whether the inspection is enabled in the project, and, if it requires procedural macros,
    /// they are enabled too.
    pub fn is_enabled(db: &RoverDb) -> bool {
        InspectionProfile::is_tool_enabled(
            db,
            RsUnusedImportInspection::SHORT_NAME,
            RsLocalInspectionTool::is_enabled_by_default(&RsUnusedImportInspection::default()),
        ) && RsUnusedImportInspection::check_proc_macros_match(db)
    }

    fn check_proc_macros_match(_db: &RoverDb) -> bool {
        if is_unit_test_mode() {
            return true;
        }
        if !RsUnusedImportInspection::default().enable_only_if_proc_macros_enabled {
            return true;
        }
        ProcMacroApplicationService::is_fully_enabled()
    }

    fn visit_use_item(
        &self,
        db: &RoverDb,
        item: &PsiNode<RsUseItem>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        if !is_applicable_for_use_item(db, item) {
            return;
        }

        if self.ignore_doctest && item.is_doctest_injection(db) {
            return;
        }
        if self.enable_only_if_proc_macros_enabled
            && !ProcMacroApplicationService::is_fully_enabled()
            && !is_unit_test_mode()
        {
            return;
        }

        let Some(owner) = item.context(db).and_then(AnyRsItemsOwner::from_psi_node) else {
            return;
        };
        let usage = owner.path_usage(db);

        let Some(speck) = item.use_speck(db) else {
            return;
        };

        let mut unused_speck_set = FxHashSet::default();
        self.store_use_speck_usage(db, &speck, &usage, &mut unused_speck_set);
        self.mark_unused_specks(db, &speck, &unused_speck_set, holder);
    }

    /// Traverses all use specks recursively and stores information about their usage.
    fn store_use_speck_usage(
        &self,
        db: &RoverDb,
        use_speck: &PsiNode<RsUseSpeck>,
        usage: &PathUsageMap,
        unused_speck_set: &mut FxHashSet<PsiNode<RsUseSpeck>>,
    ) {
        let is_used = match use_speck.use_group(db) {
            None => is_use_speck_used(db, use_speck, usage),
            Some(group) => {
                let specks = group.use_speck_list(db);
                for speck in &specks {
                    self.store_use_speck_usage(db, speck, usage, unused_speck_set);
                }
                specks.iter().any(|speck| !unused_speck_set.contains(speck))
            }
        };
        if !is_used {
            unused_speck_set.insert(use_speck.clone());
        }
    }

    fn mark_unused_specks(
        &self,
        db: &RoverDb,
        use_speck: &PsiNode<RsUseSpeck>,
        unused_speck_set: &FxHashSet<PsiNode<RsUseSpeck>>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        let used = !unused_speck_set.contains(use_speck);

        if !used {
            self.mark_as_unused(db, use_speck, holder);
        } else if let Some(group) = use_speck.use_group(db) {
            for speck in group.use_speck_list(db) {
                self.mark_unused_specks(db, &speck, unused_speck_set, holder);
            }
        }
    }

    fn mark_as_unused(
        &self,
        db: &RoverDb,
        use_speck: &PsiNode<RsUseSpeck>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        let element = get_highlight_element(db, use_speck);
        // https://github.com/intellij-rust/intellij-rust/issues/7565
        let fixes: Vec<Box<dyn LocalQuickFix>> = if use_speck.is_doctest_injection(db) {
            Vec::new()
        } else {
            let mut fixes: Vec<Box<dyn LocalQuickFix>> =
                vec![Box::new(RemoveImportFix::new(element.clone()))];
            let file_id = use_speck
                .find_macro_call_expanded_from(db)
                .map_or_else(|| use_speck.psi().file_id(), |call| call.psi().file_id());
            if let Some(file_id) = file_id {
                fixes.push(Box::new(OptimizeImportsFix::new(file_id)));
            }
            fixes
        };
        self.register_lint_problem(
            db,
            holder,
            &element,
            RsBundle::message("inspection.message.unused.import", &[&use_speck.text(db)]),
            RsLintHighlightingType::UNUSED_SYMBOL,
            fixes,
        );
    }
}

impl RsLocalInspectionTool for RsUnusedImportInspection {
    fn short_name(&self) -> &'static str {
        RsUnusedImportInspection::SHORT_NAME
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.unused.import.display.name", &[])
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        if let Some(item) = node_of::<RsUseItem>(element) {
            self.visit_use_item(db, &item, holder);
        }
    }
}

impl RsLintInspection for RsUnusedImportInspection {
    fn get_lint(&self, _element: &PsiNode<RsNode>) -> Option<RsLint> {
        Some(RsLint::UnusedImports)
    }
}

/// The use item of a top-level use speck, the use speck itself otherwise.
fn get_highlight_element(db: &RoverDb, use_speck: &PsiNode<RsUseSpeck>) -> PsiNode<RsNode> {
    match use_speck.parent(db) {
        Some(parent) if parent.cast::<RsUseItem>().is_some() => parent,
        _ => use_speck.psi(),
    }
}

/// Public imports of library crates are always considered used, as are imports removed by
/// `cfg` attributes.
fn is_applicable_for_use_item(db: &RoverDb, item: &PsiNode<RsUseItem>) -> bool {
    let crate_ = item.containing_crate(db);
    if item.visibility(db) == RsVisibility::Public && crate_.kind().is_lib() {
        return false;
    }
    item.exists_after_expansion_with_crate(db, Some(&crate_))
}

pub trait RsUnusedImportInspectionRsUseSpeckExt {
    /// Returns true if this use speck has at least one usage in its containing owner (module
    /// or function). A usage can be either a path that uses the import of the use speck or a
    /// method call/associated item available through a trait that is imported by this use
    /// speck.
    fn is_used(&self, db: &RoverDb, path_usage: &PathUsageMap) -> bool;
}

impl RsUnusedImportInspectionRsUseSpeckExt for PsiNode<RsUseSpeck> {
    fn is_used(&self, db: &RoverDb, path_usage: &PathUsageMap) -> bool {
        let Some(use_item) = self.ancestor_strict::<PsiNode<RsUseItem>>(db) else {
            return true;
        };
        if !is_applicable_for_use_item(db, &use_item) {
            return true;
        }
        is_use_speck_used(db, self, path_usage)
            || RsLint::UnusedImports.explicit_level(db, &use_item) == Some(RsLintLevel::Allow)
    }
}

fn is_use_speck_used(db: &RoverDb, use_speck: &PsiNode<RsUseSpeck>, usage: &PathUsageMap) -> bool {
    let Some(path) = use_speck.path(db) else {
        return true;
    };
    if path.resolve_status(db) != PathResolveStatus::Resolved {
        return true;
    }

    let items = if use_speck.is_star_import(db) {
        let Some(module) = path
            .reference(db)
            .and_then(|reference| reference.resolve(db))
            .and_then(|element| element.cast::<AnyRsMod>())
        else {
            return true;
        };
        let Some(context) = use_speck.containing_mod(db) else {
            return true;
        };
        module.exported_items(db, &context)
    } else {
        let Some(reference) = path.reference(db) else {
            return true;
        };
        let items = reference.multi_resolve(db);
        let Some(name) = use_speck.item_name(db, true) else {
            return true;
        };
        // `use some_crate as _;` links a crate from the extern prelude, which rustc doesn't
        // report.
        if name == "_"
            && path.qualifier(db).is_none()
            && items.iter().any(|item| {
                item.cast::<AnyRsMod>()
                    .is_some_and(|module| module.is_crate_root(db))
            })
        {
            return true;
        }
        items
            .into_iter()
            .filter_map(|item| item.cast::<AnyRsNamedElement>())
            .map(|item| NamedItem {
                name: name.clone(),
                item,
            })
            .collect()
    };

    items.iter().any(|NamedItem { name, item }| {
        is_item_used_in_same_mod(db, item, name, usage)
            || is_item_used_in_other_mods(db, item, name, use_speck)
    })
}

fn is_item_used_in_same_mod(
    db: &RoverDb,
    item: &AnyRsNamedElement,
    import_name: &str,
    usage: &PathUsageMap,
) -> bool {
    let trait_item = item.cast::<PsiNode<RsTraitItem>>();
    let used = usage
        .path_usages
        .get(import_name)
        .is_some_and(|items| items.contains(&AnyRsElement::from(item.clone())))
        || trait_item
            .as_ref()
            .is_some_and(|trait_item| usage.trait_usages.contains(trait_item));
    let probably_used = usage.unresolved_paths.contains(import_name)
        || trait_item.is_some_and(|trait_item| {
            trait_item.expanded_members(db).iter().any(|member| {
                member
                    .name(db)
                    .is_some_and(|name| usage.unresolved_methods.contains(&name))
            })
        });
    used || probably_used
}

fn is_item_used_in_other_mods(
    db: &RoverDb,
    item: &AnyRsNamedElement,
    import_name: &str,
    use_speck: &PsiNode<RsUseSpeck>,
) -> bool {
    let Some(use_item) = use_speck.ancestor_strict::<PsiNode<RsUseItem>>(db) else {
        return true;
    };
    let Some(import_mod) = use_item.containing_mod(db) else {
        return true;
    };
    let use_item_visibility_mod = match use_item.visibility(db) {
        RsVisibility::Private => {
            if !import_mod.has_child_modules(db) {
                return false;
            }
            import_mod.clone()
        }
        RsVisibility::Restricted(visibility_mod) => visibility_mod,
        // we handle public imports in binary crates only, so this is effectively `pub(crate)` import
        RsVisibility::Public => {
            let Some(crate_root) = import_mod.crate_root(db) else {
                return true;
            };
            crate_root
        }
    };
    if matches!(item, AnyRsNamedElement::TraitItem(_)) {
        // TODO we should search usages for all methods of the trait
        return true;
    }

    let search_scope =
        RsPsiImplUtil::get_declaration_use_scope(db, &AnyRsElement::from(use_item.clone()));
    !item.process_references_with_aliases(db, search_scope.as_ref(), import_name, &mut |element| {
        !is_import_needed_for_reference(db, element, &use_item_visibility_mod, &import_mod)
    })
}

/// Whether the import of `import_mod`, visible in `import_visibility_mod`, may be needed for
/// `reference` from another module, that is, `reference` sees the import through glob
/// imports.
fn is_import_needed_for_reference(
    db: &RoverDb,
    reference: &AnyRsElement,
    import_visibility_mod: &AnyRsMod,
    import_mod: &AnyRsMod,
) -> bool {
    let Some(reference_mod) = reference.containing_mod(db) else {
        return false;
    };
    if reference_mod == *import_mod {
        // References from same mod are already checked
        // Note that this check should be performed after `findExpansionElements`
        return false;
    }
    if !reference_mod.super_mods(db).contains(import_visibility_mod) {
        // We should check references only from mods inside use item visibility scope
        return false;
    }

    match reference {
        AnyRsElement::Path(path) => match path.qualifier(db) {
            None => has_transitive_glob_import_to(db, &reference_mod, import_mod),
            Some(qualifier) => {
                let Some(qualifier_target) = qualifier
                    .reference(db)
                    .and_then(|reference| reference.resolve(db))
                    .and_then(|element| element.cast::<AnyRsMod>())
                else {
                    return false;
                };
                has_transitive_glob_import_to(db, &qualifier_target, import_mod)
            }
        },
        AnyRsElement::PatBinding(_) => {
            has_transitive_glob_import_to(db, &reference_mod, import_mod)
        }
        _ => false,
    }
}

fn has_transitive_glob_import_to(db: &RoverDb, mod_: &AnyRsMod, target: &AnyRsMod) -> bool {
    if mod_ == target {
        return true;
    }
    let Some(crate_id) = mod_
        .containing_crate(db)
        .as_not_fake()
        .and_then(|crate_| crate_.id())
    else {
        return false;
    };
    if Some(crate_id) != target.containing_crate(db).id() {
        // we consider `pub` imports as always used,
        // so any possible usage of import will be in same crate
        return false;
    }
    let Some(def_map) = db.def_map_service().get_or_update_if_needed(db, crate_id) else {
        return false;
    };
    def_map.has_transitive_glob_import(db, mod_, target)
}

pub trait RsUnusedImportInspectionRsElementExt {
    /// Like searching the references of the element, but takes into account reexports with
    /// aliases: processes the reference elements named `identifier` that refer to this
    /// element. Returns `true` if `original_processor` returns `true` for all references;
    /// returning `false` stops the processing.
    fn process_references_with_aliases(
        &self,
        db: &RoverDb,
        search_scope: Option<&SearchScope>,
        identifier: &str,
        original_processor: &mut dyn FnMut(&AnyRsElement) -> bool,
    ) -> bool;
}

impl<T: RsElement> RsUnusedImportInspectionRsElementExt for T {
    fn process_references_with_aliases(
        &self,
        db: &RoverDb,
        search_scope: Option<&SearchScope>,
        identifier: &str,
        original_processor: &mut dyn FnMut(&AnyRsElement) -> bool,
    ) -> bool {
        let Some(target) = AnyRsElement::from_psi_node(self.psi()) else {
            return true;
        };
        let search_scope = search_scope
            .cloned()
            .unwrap_or(SearchScope::Global(GlobalSearchScope::All));
        let mut roots = Vec::new();
        collect_scope_roots(db, &search_scope, &mut roots);
        roots.iter().all(|root| {
            process_elements_with_word(db, root, identifier, &mut |element| {
                process_element(db, element, &target, identifier, original_processor)
            })
        })
    }
}

/// Processes `element`, which may be a reference to `target`, with `original_processor`.
/// Returns `false` to stop the processing.
fn process_element(
    db: &RoverDb,
    element: &SyntaxElement,
    target: &AnyRsElement,
    identifier: &str,
    original_processor: &mut dyn FnMut(&AnyRsElement) -> bool,
) -> bool {
    let node = match element {
        SyntaxElement::Token(token) => {
            if let Some(expansion_elements) = token.find_expansion_elements(db, &AttrCache::NoCache)
            {
                return expansion_elements.iter().all(|expansion_element| {
                    process_element(
                        db,
                        &SyntaxElement::Token(expansion_element.clone()),
                        target,
                        identifier,
                        original_processor,
                    ) && expansion_element.parent_ancestors().all(|ancestor| {
                        process_element(
                            db,
                            &SyntaxElement::Node(ancestor),
                            target,
                            identifier,
                            original_processor,
                        )
                    })
                });
            }
            return true;
        }
        SyntaxElement::Node(node) => node,
    };
    let psi = PsiNode::new(RsNode::from(node.clone()));
    let Some(reference) = reference_named(db, &psi, identifier) else {
        return true;
    };
    if !reference.is_reference_to(db, target) {
        return true;
    }
    match AnyRsElement::from_psi_node(psi) {
        Some(element) => original_processor(&element),
        None => true,
    }
}

/// The reference of `element` if it is a reference element with the reference name `name`.
fn reference_named(
    db: &RoverDb,
    element: &PsiNode<RsNode>,
    name: &str,
) -> Option<Box<dyn RsReference>> {
    macro_rules! reference_named {
        ($($kind:ident => $node:ident,)+) => {
            match SyntaxKind::from_raw(element.raw_kind())? {
                $(SyntaxKind::$kind => {
                    let node = element.cast::<nodes::$node>()?;
                    if RsReferenceElementBase::reference_name(&node, db).as_deref() != Some(name) {
                        return None;
                    }
                    RsReferenceElement::reference(&node, db)
                })+
                SyntaxKind::PATH => {
                    let node = element.cast::<nodes::RsPath>()?;
                    if RsReferenceElementBase::reference_name(&node, db).as_deref() != Some(name) {
                        return None;
                    }
                    RsReferenceElement::reference(&node, db)
                        .map(|reference| reference as Box<dyn RsReference>)
                }
                _ => None,
            }
        };
    }
    reference_named! {
        PAT_BINDING => RsPatBinding,
        METHOD_CALL => RsMethodCall,
        FIELD_LOOKUP => RsFieldLookup,
        STRUCT_LITERAL_FIELD => RsStructLiteralField,
        LABEL => RsLabel,
        LIFETIME => RsLifetime,
        MACRO_REFERENCE => RsMacroReference,
        EXTERN_CRATE_ITEM => RsExternCrateItem,
        MOD_DECL_ITEM => RsModDeclItem,
        BINARY_OP => RsBinaryOp,
        INDEX_EXPR => RsIndexExpr,
        MACRO_BODY_IDENT => RsMacroBodyIdent,
        MACRO_BODY_QUOTE_IDENT => RsMacroBodyQuoteIdent,
        PAT_FIELD_FULL => RsPatFieldFull,
    }
}

/// The roots of the trees to search for words in `scope`.
fn collect_scope_roots(db: &RoverDb, scope: &SearchScope, roots: &mut Vec<SyntaxNode>) {
    match scope {
        SearchScope::Local(local) => {
            roots.extend(
                local
                    .scope
                    .iter()
                    .filter_map(|element| element.try_syntax(db)),
            );
        }
        SearchScope::Union(scopes) => {
            for scope in scopes {
                collect_scope_roots(db, scope, roots);
            }
        }
        SearchScope::Global(_) | SearchScope::Directory { .. } => {
            roots.extend(
                db.files()
                    .file_ids()
                    .into_iter()
                    .filter(|&file_id| file_in_scope(db, scope, file_id))
                    .filter_map(|file_id| db.rust_syntax(file_id)),
            );
        }
    }
}

fn file_in_scope(db: &RoverDb, scope: &SearchScope, file_id: rover_base::ids::FileId) -> bool {
    let Some(data) = db.file_data(file_id) else {
        return false;
    };
    if data.kind() != FileKind::Rust {
        return false;
    }
    match scope {
        SearchScope::Global(global) => global.contains(file_id, data.source_root()),
        SearchScope::Directory {
            path,
            with_subdirectories,
        } => {
            let file_path = data.path();
            if *with_subdirectories {
                file_path.starts_with(path)
            } else {
                file_path.parent().as_ref() == Some(path)
            }
        }
        SearchScope::Local(_) => false,
        SearchScope::Union(scopes) => scopes.iter().any(|scope| file_in_scope(db, scope, file_id)),
    }
}

/// Calls `processor` for the identifier tokens `word` in the tree of `root` and for their
/// ancestors up to `root`. Returns `false` if the processor does.
fn process_elements_with_word(
    db: &RoverDb,
    root: &SyntaxNode,
    word: &str,
    processor: &mut dyn FnMut(&SyntaxElement) -> bool,
) -> bool {
    if word.is_empty() {
        return true;
    }
    let _ = db;
    let text = root.text();
    let root_start = root.text_range().start();
    for (index, _) in text.match_indices(word) {
        let offset = root_start + TextSize::new(index as u32);
        let Some(token) = root.token_at_offset(offset).right_biased() else {
            continue;
        };
        let token_text = token.text();
        let (prefix_len, bare_text) = match token_text.strip_prefix("r#") {
            Some(bare) => (2, bare),
            None => (0, token_text),
        };
        if bare_text != word || token.text_range().start() + TextSize::new(prefix_len) != offset {
            continue;
        }
        if !processor(&SyntaxElement::Token(token.clone())) {
            return false;
        }
        for ancestor in token.parent_ancestors() {
            let is_root = ancestor == *root;
            if !processor(&SyntaxElement::Node(ancestor)) {
                return false;
            }
            if is_root {
                break;
            }
        }
    }
    true
}
