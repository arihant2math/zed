//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/RsImportOptimizer.kt

use std::sync::Arc;

use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::AnyRsItemsOwner;
use rover_core::psi::rs_file::{RsFile, RsFileBase};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsUseGroup, RsUseItem, RsUseSpeck};
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::framework::action::ActionContext;
use crate::inspections::lints::PathUsageMap;

/// "Optimize imports": removes unused imports, sorts `use` items and the specks of use groups,
/// removes braces around single specks, and sorts `extern crate` items.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct RsImportOptimizer;

impl RsImportOptimizer {
    pub fn supports(&self, file: &RsFileBase) -> bool {
        matches!(file, RsFileBase::File(_))
    }

    /// Optimizes the imports of `file`, after committing the pending modifications of `ctx`.
    pub fn process_file(&self, ctx: &mut ActionContext<'_>, file: &RsFile) {
        todo!()
    }

    fn reorder_extern_crates(&self, db: &RoverDb, editor: &mut SyntaxEditor, file: &RsFile) {
        todo!()
    }

    fn optimize_and_reorder_use_items(
        &self,
        db: &RoverDb,
        editor: &mut SyntaxEditor,
        file: &RsFile,
    ) {
        todo!()
    }

    /// Removes the unused imports of the modules of `file` and simplifies their use groups,
    /// without reordering `use` items.
    pub fn optimize_use_items(db: &RoverDb, editor: &mut SyntaxEditor, file: &RsFile) {
        todo!()
    }

    fn optimize_use_item(
        db: &RoverDb,
        editor: &mut SyntaxEditor,
        use_item: &PsiNode<RsUseItem>,
        path_usage: Option<&PathUsageMap>,
    ) {
        todo!()
    }

    /// Returns `false` if `use_speck` is empty and should be removed. `path_usage` is computed
    /// before any modification.
    fn optimize_use_speck(
        db: &RoverDb,
        editor: &mut SyntaxEditor,
        use_speck: &PsiNode<RsUseSpeck>,
        path_usage: Option<&PathUsageMap>,
    ) -> bool {
        todo!()
    }

    /// Sorts the specks of `use_group` with `COMPARATOR_FOR_SPECKS_IN_USE_GROUP`.
    pub fn sort_use_specks(
        db: &RoverDb,
        editor: &mut SyntaxEditor,
        use_group: &PsiNode<RsUseGroup>,
    ) {
        todo!()
    }

    /// Returns `true` if the braces of a trivial group were removed, e.g.
    /// `use aaa::{bbb};` -> `use aaa::bbb;`.
    fn remove_curly_braces_if_possible(
        db: &RoverDb,
        editor: &mut SyntaxEditor,
        use_speck: &PsiNode<RsUseSpeck>,
    ) -> bool {
        todo!()
    }

    /// Returns `true` if `use_speck` has an empty group and was removed, e.g.
    /// `use aaa::{bbb::{}, ccc, ddd};` -> `use aaa::{ccc, ddd};`. A speck that is the whole
    /// `use` item is left for the caller to remove.
    fn remove_use_speck_if_empty(
        db: &RoverDb,
        editor: &mut SyntaxEditor,
        use_speck: &PsiNode<RsUseSpeck>,
    ) -> bool {
        todo!()
    }

    fn replace_order_of_use_items(
        db: &RoverDb,
        editor: &mut SyntaxEditor,
        scope: &AnyRsItemsOwner,
        uses: &[PsiNode<RsUseItem>],
        path_usage: Option<&PathUsageMap>,
    ) {
        todo!()
    }
}

/// Calls `callback` for every module and block of `file` with its `use` items (except
/// re-exports of legacy macros) and their usages.
fn for_each_scope(
    db: &RoverDb,
    file: &RsFile,
    callback: impl FnMut(AnyRsItemsOwner, Vec<PsiNode<RsUseItem>>, Option<Arc<PathUsageMap>>),
) {
    todo!()
}

/// The usages of paths in `scope`, `None` if the unused import inspection is disabled.
fn get_path_usage(db: &RoverDb, scope: &AnyRsItemsOwner) -> Option<Arc<PathUsageMap>> {
    todo!()
}

/// Whether the item re-exports a `macro_rules!` macro, e.g. `pub(crate) use foo;` or
/// `pub(crate) use foo_ as foo;`.
fn is_reexport_of_legacy_macro_rs_use_item(db: &RoverDb, use_item: &PsiNode<RsUseItem>) -> bool {
    todo!()
}

fn is_reexport_of_legacy_macro_rs_use_speck(db: &RoverDb, use_speck: &PsiNode<RsUseSpeck>) -> bool {
    todo!()
}
