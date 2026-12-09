//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/DeriveTraitsFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::types::ty::AnyRsStructOrEnumItemElement;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsOuterAttr;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Derives traits for a struct or an enum, extending its `derive` attribute if it has one.
#[derive(Debug, Clone)]
pub struct DeriveTraitsFix {
    item: AnyRsStructOrEnumItemElement,
    /// The comma-separated traits.
    traits: String,
    item_name: Option<String>,
}

impl DeriveTraitsFix {
    pub fn new(db: &RoverDb, item: AnyRsStructOrEnumItemElement, traits: String) -> DeriveTraitsFix {
        let item_name = DeriveTraitsFix::item_name(db, &item);
        DeriveTraitsFix {
            item,
            traits,
            item_name,
        }
    }

    fn item_name(db: &RoverDb, item: &AnyRsStructOrEnumItemElement) -> Option<String> {
        todo!()
    }

    /// Derives `traits`, comma-separated, for `item`.
    pub fn invoke(ctx: &mut ActionContext<'_>, item: &AnyRsStructOrEnumItemElement, traits: &str) {
        todo!()
    }

    /// Appends `traits` to the arguments of `derive_attr`.
    fn update_derive_attr(
        ctx: &mut ActionContext<'_>,
        psi_factory: &RsPsiFactory,
        derive_attr: &PsiNode<RsOuterAttr>,
        traits: &str,
    ) {
        todo!()
    }

    /// Adds `#[derive(traits)]` before the first keyword of `item`.
    fn create_derive_attr(
        ctx: &mut ActionContext<'_>,
        psi_factory: &RsPsiFactory,
        item: &AnyRsStructOrEnumItemElement,
        traits: &str,
    ) {
        todo!()
    }
}

impl RsQuickFixBase for DeriveTraitsFix {
    type Element = AnyRsStructOrEnumItemElement;

    fn element(&self) -> &AnyRsStructOrEnumItemElement {
        &self.item
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.derive.trait", &[])
    }

    fn text(&self) -> String {
        RsBundle::message(
            "intention.name.add.derive.to",
            &[&self.traits, &self.item_name.as_deref().unwrap_or("")],
        )
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &AnyRsStructOrEnumItemElement) {
        DeriveTraitsFix::invoke(ctx, element, &self.traits);
    }
}
