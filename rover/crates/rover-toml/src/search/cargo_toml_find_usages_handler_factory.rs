//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/search/CargoTomlFindUsagesHandlerFactory.kt

use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::red::SyntaxElement;
use rover_syntax::toml_syntax::TomlKeySegment;

use crate::toml::{UtilTomlKeySegmentExt, toml_plugin_is_abi_compatible};

/// Finds usages of the element it was created for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CargoTomlFindUsagesHandler {
    psi_element: SyntaxElement,
}

impl CargoTomlFindUsagesHandler {
    pub fn new(psi_element: SyntaxElement) -> CargoTomlFindUsagesHandler {
        CargoTomlFindUsagesHandler { psi_element }
    }

    pub fn psi_element(&self) -> &SyntaxElement {
        &self.psi_element
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct CargoTomlFindUsagesHandlerFactory;

impl CargoTomlFindUsagesHandlerFactory {
    pub fn can_find_usages(&self, db: &RoverDb, element: &SyntaxElement) -> bool {
        if !toml_plugin_is_abi_compatible() {
            return false;
        }
        element
            .as_node()
            .and_then(|node| TomlKeySegment::cast(node.clone()))
            .is_some_and(|segment| segment.is_feature_def(db))
    }

    pub fn create_find_usages_handler(
        &self,
        element: &SyntaxElement,
        _for_highlight_usages: bool,
    ) -> CargoTomlFindUsagesHandler {
        CargoTomlFindUsagesHandler::new(element.clone())
    }
}
