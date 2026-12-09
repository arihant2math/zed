//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/structure/RsMacroExpandedFilter.kt

use rover_base::bundle::RsBundle;
use rover_base::icons::RsIcons;
use rover_core::macros::RsExpandedElementPsiElementExt;
use rover_core::psi::element::PsiElement;
use rover_db::RoverDb;

use crate::structure::{ActionPresentationData, Filter, RsStructureViewElement};

/// Hides the structure view nodes of the items expanded from macros unless toggled on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct RsMacroExpandedFilter;

impl RsMacroExpandedFilter {
    pub const ID: &str = "STRUCTURE_VIEW_MACRO_EXPANDED_FILTER";
}

impl Filter for RsMacroExpandedFilter {
    fn presentation(&self) -> ActionPresentationData {
        ActionPresentationData::new(
            RsBundle::message("structure.view.show.macro.expanded", &[]),
            None,
            Some(RsIcons::MACRO_EXPANSION),
        )
    }

    fn name(&self) -> &'static str {
        RsMacroExpandedFilter::ID
    }

    fn is_visible(&self, db: &RoverDb, tree_node: &RsStructureViewElement) -> bool {
        !tree_node.value().psi().is_expanded_from_macro(db)
    }

    fn is_reverted(&self) -> bool {
        true
    }
}
