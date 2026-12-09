//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/navigation/goto/RsImplsSearch.kt

use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode};
use rover_core::psi::ext::{
    AnyRsAbstractable, RsAbstractableExt, RsStructOrEnumItemElementExt, RsTraitItemExt,
};
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsEnumItem, RsImplItem, RsStructItem, RsTraitItem};

/// The implementations of structs, enums, traits and associated items, the executor of
/// IntelliJ's `DefinitionsScopedSearch`.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsImplsSearch;

impl RsImplsSearch {
    /// Passes the implementations of `element` to `consumer` until it returns `false`.
    /// Elements that can't have implementations have none.
    pub fn process_query(
        &self,
        db: &RoverDb,
        element: &AnyRsElement,
        consumer: &mut dyn FnMut(AnyRsElement) -> bool,
    ) {
        let psi = element.psi();
        let implementations: Vec<AnyRsElement> = match psi.kind() {
            SyntaxKind::STRUCT_ITEM => {
                let Some(item) = psi.cast::<RsStructItem>() else {
                    return;
                };
                impls_to_elements(item.search_for_implementations(db))
            }
            SyntaxKind::ENUM_ITEM => {
                let Some(item) = psi.cast::<RsEnumItem>() else {
                    return;
                };
                impls_to_elements(item.search_for_implementations(db))
            }
            SyntaxKind::TRAIT_ITEM => {
                let Some(item) = psi.cast::<RsTraitItem>() else {
                    return;
                };
                impls_to_elements(RsTraitItemExt::search_for_implementations(&item, db))
            }
            _ => {
                let Some(abstractable) = AnyRsAbstractable::from_psi_node(psi) else {
                    return;
                };
                RsAbstractableExt::search_for_implementations(&abstractable, db)
                    .into_iter()
                    .filter_map(|item| AnyRsElement::from_psi_node(item.psi()))
                    .collect()
            }
        };
        for implementation in implementations {
            if !consumer(implementation) {
                return;
            }
        }
    }
}

fn impls_to_elements(impls: Vec<PsiNode<RsImplItem>>) -> Vec<AnyRsElement> {
    impls
        .into_iter()
        .filter_map(|item| AnyRsElement::from_psi_node(item.psi()))
        .collect()
}
