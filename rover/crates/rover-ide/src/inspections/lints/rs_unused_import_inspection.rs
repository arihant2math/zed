//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/lints/RsUnusedImportInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{
    AnyRsElement, AnyRsMod, AnyRsNamedElement, PsiNode, RsElement, RsNode,
};
use rover_core::psi::rs_psi_impl_util::SearchScope;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsUseItem, RsUseSpeck};
use rover_syntax::red::SyntaxElement;
use rustc_hash::FxHashSet;

use crate::framework::annotator::RsProblemsHolder;
use crate::inspections::RsLocalInspectionTool;
use crate::inspections::lints::rs_lint::RsLint;
use crate::inspections::lints::rs_lint_inspection::{RsLintInspection, node_of};
use crate::inspections::lints::rs_path_usage_analysis::PathUsageMap;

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
        todo!()
    }

    fn check_proc_macros_match(db: &RoverDb) -> bool {
        todo!()
    }

    fn visit_use_item(
        &self,
        db: &RoverDb,
        item: &PsiNode<RsUseItem>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        todo!()
    }

    /// Traverses all use specks recursively and stores information about their usage.
    fn store_use_speck_usage(
        &self,
        db: &RoverDb,
        use_speck: &PsiNode<RsUseSpeck>,
        usage: &PathUsageMap,
        unused_speck_set: &mut FxHashSet<PsiNode<RsUseSpeck>>,
    ) {
        todo!()
    }

    fn mark_unused_specks(
        &self,
        db: &RoverDb,
        use_speck: &PsiNode<RsUseSpeck>,
        unused_speck_set: &FxHashSet<PsiNode<RsUseSpeck>>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        todo!()
    }

    fn mark_as_unused(
        &self,
        db: &RoverDb,
        use_speck: &PsiNode<RsUseSpeck>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        todo!()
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
    todo!()
}

/// Public imports of library crates are always considered used, as are imports removed by
/// `cfg` attributes.
fn is_applicable_for_use_item(db: &RoverDb, item: &PsiNode<RsUseItem>) -> bool {
    todo!()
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
        todo!()
    }
}

fn is_use_speck_used(db: &RoverDb, use_speck: &PsiNode<RsUseSpeck>, usage: &PathUsageMap) -> bool {
    todo!()
}

fn is_item_used_in_same_mod(
    db: &RoverDb,
    item: &AnyRsNamedElement,
    import_name: &str,
    usage: &PathUsageMap,
) -> bool {
    todo!()
}

fn is_item_used_in_other_mods(
    db: &RoverDb,
    item: &AnyRsNamedElement,
    import_name: &str,
    use_speck: &PsiNode<RsUseSpeck>,
) -> bool {
    todo!()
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
    todo!()
}

fn has_transitive_glob_import_to(db: &RoverDb, mod_: &AnyRsMod, target: &AnyRsMod) -> bool {
    todo!()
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
        todo!()
    }
}
