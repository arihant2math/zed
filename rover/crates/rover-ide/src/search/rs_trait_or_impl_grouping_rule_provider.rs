//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/search/RsTraitOrImplGroupingRuleProvider.kt

use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::psi::ext::AnyRsTraitOrImpl;
use rover_db::RoverDb;

/// Groups usages by the trait or impl they are in.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsTraitOrImplGroupingRuleProvider;

impl RsTraitOrImplGroupingRuleProvider {
    pub fn get_usage_grouping_rule(&self) -> RsImplGroupingRule {
        RsImplGroupingRule
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct RsImplGroupingRule;

impl RsImplGroupingRule {
    /// The group of the usage. `usage_element` is the element of the usage, `None` if the usage
    /// is not bound to an element.
    pub fn get_parent_group_for(
        &self,
        db: &RoverDb,
        usage_element: Option<&PsiNode<RsNode>>,
    ) -> Option<RsImplUsageGroup> {
        todo!()
    }
}

/// The usage group of a trait or impl. Impls are named `Trait for Type` or `Type`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsImplUsageGroup {
    pub trait_or_impl: AnyRsTraitOrImpl,
    name: Option<String>,
}

impl RsImplUsageGroup {
    pub fn new(db: &RoverDb, trait_or_impl: AnyRsTraitOrImpl) -> RsImplUsageGroup {
        todo!()
    }

    pub fn get_presentable_group_text(&self, db: &RoverDb) -> String {
        self.name
            .clone()
            .unwrap_or_else(|| self.default_presentable_text(db))
    }

    pub fn get_presentable_name(&self, db: &RoverDb) -> String {
        self.name
            .clone()
            .unwrap_or_else(|| self.default_presentable_text(db))
    }

    fn default_presentable_text(&self, db: &RoverDb) -> String {
        todo!()
    }
}
