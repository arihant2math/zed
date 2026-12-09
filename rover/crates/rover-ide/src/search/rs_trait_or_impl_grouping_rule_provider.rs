//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/search/RsTraitOrImplGroupingRuleProvider.kt

use rover_base::bundle::RsBundle;
use rover_core::presentation::rs_psi_renderer::{
    RsPsiRendererRsTraitRefExt, RsPsiRendererRsTypeReferenceExt,
};
use rover_core::psi::element::PsiElement;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::psi::ext::{AnyRsTraitOrImpl, RsNamedElement};
use rover_core::types::substitution::Substitution;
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
        let trait_or_impl = usage_element?.ancestor_or_self::<AnyRsTraitOrImpl>(db)?;
        Some(RsImplUsageGroup::new(db, trait_or_impl))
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
        let name = match &trait_or_impl {
            AnyRsTraitOrImpl::ImplItem(impl_item) => impl_item.type_reference(db).map(|type_ref| {
                let type_ = type_ref.get_stub_only_text(db, &Substitution::empty(), false, true);
                match impl_item.trait_ref(db) {
                    Some(trait_ref) => {
                        let trait_ =
                            trait_ref.get_stub_only_text(db, &Substitution::empty(), false);
                        RsBundle::message("0.for.1", &[&trait_, &type_])
                    }
                    None => type_,
                }
            }),
            AnyRsTraitOrImpl::TraitItem(_) => None,
        };
        RsImplUsageGroup {
            trait_or_impl,
            name,
        }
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
        match &self.trait_or_impl {
            AnyRsTraitOrImpl::TraitItem(trait_item) => trait_item.name(db),
            AnyRsTraitOrImpl::ImplItem(_) => None,
        }
        .map(|name| name.to_string())
        .unwrap_or_default()
    }
}
