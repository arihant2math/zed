//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/search/RsFindUsagesProvider.kt

use rover_core::psi::element::{AnyRsElement, AnyRsNamedElement, FromPsiNode, PsiElement};
use rover_core::psi::ext::RsNamedElement;
use rover_db::RoverDb;

use crate::search::RsWordScanner;

#[derive(Debug, Clone, Copy, Default)]
pub struct RsFindUsagesProvider;

impl RsFindUsagesProvider {
    pub fn words_scanner(&self) -> RsWordScanner {
        RsWordScanner::new()
    }

    pub fn can_find_usages_for(&self, element: &AnyRsElement) -> bool {
        AnyRsNamedElement::from_psi_node(element.psi()).is_some()
    }

    pub fn get_help_id(&self, _element: &AnyRsElement) -> &'static str {
        "reference.dialogs.findUsages.other"
    }

    pub fn get_type(&self, _element: &AnyRsElement) -> &'static str {
        ""
    }

    pub fn get_descriptive_name(&self, db: &RoverDb, element: &AnyRsElement) -> String {
        AnyRsNamedElement::from_psi_node(element.psi())
            .and_then(|named| named.name(db))
            .map(|name| name.to_string())
            .unwrap_or_default()
    }

    pub fn get_node_text(&self, _element: &AnyRsElement, _use_full_name: bool) -> &'static str {
        ""
    }
}
