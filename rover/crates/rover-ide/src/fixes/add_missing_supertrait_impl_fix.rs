//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/AddMissingSupertraitImplFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_core::types::{BoundElement, RsPsiSubstitution};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsImplItem, RsTraitItem, RsTraitRef, RsTypeReference};
use rustc_hash::FxHashSet;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Implements the supertraits of the trait of an impl that the type does not implement:
///
/// ```text
/// trait A {}
/// trait B: A {}
///
/// struct S;
///
/// impl B/*caret*/ for S {}
///
/// // the fix adds
/// impl A for S {}
/// ```
#[derive(Debug, Clone)]
pub struct AddMissingSupertraitImplFix {
    impl_item: PsiNode<RsImplItem>,
}

impl AddMissingSupertraitImplFix {
    pub fn new(impl_item: PsiNode<RsImplItem>) -> AddMissingSupertraitImplFix {
        AddMissingSupertraitImplFix { impl_item }
    }
}

impl RsQuickFixBase for AddMissingSupertraitImplFix {
    type Element = PsiNode<RsImplItem>;

    fn element(&self) -> &PsiNode<RsImplItem> {
        &self.impl_item
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.implement.missing.supertrait.s", &[])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsImplItem>) {
        todo!()
    }
}

/// Inserts `impl SuperTrait for Type {}` with the generic parameters and bounds it needs before
/// `context`, imports what it mentions and generates its missing members.
fn implement_trait(
    ctx: &mut ActionContext<'_>,
    context: &PsiNode<RsImplItem>,
    super_trait_ref: &PsiNode<RsTraitRef>,
    type_reference: &PsiNode<RsTypeReference>,
    trait_: &BoundElement<PsiNode<RsTraitItem>>,
    substitutions: &[RsPsiSubstitution],
) {
    todo!()
}

/// Collects `trait_` and its supertraits, transitively, in depth-first order with the trait
/// references naming them, and the substitutions of those references.
fn collect_super_traits(
    db: &RoverDb,
    trait_: &BoundElement<PsiNode<RsTraitItem>>,
    ref_: &PsiNode<RsTraitRef>,
    substitutions: &mut Vec<RsPsiSubstitution>,
    ordered: &mut Vec<(BoundElement<PsiNode<RsTraitItem>>, PsiNode<RsTraitRef>)>,
    visited: &mut FxHashSet<BoundElement<PsiNode<RsTraitItem>>>,
) {
    todo!()
}
