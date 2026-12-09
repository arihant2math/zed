//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/search/RsFunctionGroupingRuleProvider.kt

use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::psi::ext::{PsiElementExt, RsNamedElement};
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsFunction;
use rover_syntax::token_type::token_set_of;

/// Groups usages by the function they are in.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsFunctionGroupingRuleProvider;

impl RsFunctionGroupingRuleProvider {
    pub fn get_usage_grouping_rule(&self) -> RsFunctionGroupingRule {
        RsFunctionGroupingRule
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct RsFunctionGroupingRule;

impl RsFunctionGroupingRule {
    /// The group of the usage. `usage_element` is the element of the usage, `None` if the usage
    /// is not bound to an element.
    pub fn get_parent_group_for(
        &self,
        db: &RoverDb,
        usage_element: Option<&PsiNode<RsNode>>,
    ) -> Option<RsFunctionUsageGroup> {
        let function = usage_element?.ancestor_or_self_with_stop_at::<PsiNode<RsFunction>>(
            db,
            token_set_of(&[SyntaxKind::IMPL_ITEM]),
        )?;
        Some(RsFunctionUsageGroup::new(function))
    }
}

/// The usage group of a function.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsFunctionUsageGroup {
    pub function: PsiNode<RsFunction>,
}

impl RsFunctionUsageGroup {
    pub fn new(function: PsiNode<RsFunction>) -> RsFunctionUsageGroup {
        RsFunctionUsageGroup { function }
    }

    pub fn presentable_name(&self, db: &RoverDb) -> String {
        self.function
            .name(db)
            .map(|name| name.to_string())
            .unwrap_or_default()
    }
}
