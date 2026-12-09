//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/search/CargoTomlUsageTypeProvider.kt

use rover_core::lang_core::RsPsiPattern;
use rover_db::RoverDb;
use rover_ide::framework::UsageType;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsLitExpr;
use rover_syntax::red::SyntaxElement;
use rover_syntax::toml_syntax::TomlLiteral;

use crate::toml::{CargoTomlPsiPattern, toml_plugin_is_abi_compatible};

/// Classifies usages of Cargo features found by find usages.
#[derive(Debug, Clone, Copy, Default)]
pub struct CargoTomlUsageTypeProvider;

impl CargoTomlUsageTypeProvider {
    const FEATURE_DEPENDENCY: UsageType = UsageType::new("Cargo feature dependency");
    const DEPENDENCY_FEATURE: UsageType = UsageType::new("Package dependency");
    const CFG_FEATURE: UsageType = UsageType::new("Cfg attribute");

    pub fn get_usage_type(&self, db: &RoverDb, element: &SyntaxElement) -> Option<UsageType> {
        if !toml_plugin_is_abi_compatible() {
            return None;
        }
        let node = element.as_node()?;
        if TomlLiteral::can_cast(node.kind()) {
            if CargoTomlPsiPattern::on_feature_dependency_literal().accepts(db, element) {
                Some(Self::FEATURE_DEPENDENCY)
            } else {
                Some(Self::DEPENDENCY_FEATURE)
            }
        } else if RsLitExpr::can_cast(node.kind()) {
            RsPsiPattern::any_cfg_feature()
                .accepts(element)
                .then_some(Self::CFG_FEATURE)
        } else {
            None
        }
    }
}
