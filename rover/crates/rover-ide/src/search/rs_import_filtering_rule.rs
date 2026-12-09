//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/search/RsImportFilteringRule.kt

use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode, RsNode};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsUseSpeck;

/// Hides usages in `use` declarations without an alias.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsImportFilteringRule;

impl RsImportFilteringRule {
    /// Whether the usage is shown. `usage_element` is the element of the usage, `None` if the
    /// usage is not bound to an element.
    pub fn is_visible(&self, db: &RoverDb, usage_element: Option<&PsiNode<RsNode>>) -> bool {
        let Some(psi) = usage_element.and_then(|it| AnyRsElement::from_psi_node(it.clone())) else {
            return true;
        };
        let use_speck = psi.ancestor_strict::<PsiNode<RsUseSpeck>>(db);
        !use_speck.is_some_and(|use_speck| use_speck.alias(db).is_none())
    }
}
