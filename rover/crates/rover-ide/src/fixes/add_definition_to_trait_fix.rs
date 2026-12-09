//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/AddDefinitionToTraitFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::AnyRsAbstractable;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsImplItem, RsPath, RsTraitItem, RsTraitRef};

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Adds the declaration of a member of a trait impl that the trait lacks to the trait.
#[derive(Debug, Clone)]
pub struct AddDefinitionToTraitFix {
    member: AnyRsAbstractable,
}

impl AddDefinitionToTraitFix {
    fn new(member: AnyRsAbstractable) -> AddDefinitionToTraitFix {
        AddDefinitionToTraitFix { member }
    }

    /// The fix for `member` of a trait impl if the trait reference and the member do not
    /// mention concrete types for generic parameters of the trait.
    pub fn create_if_compatible(
        db: &RoverDb,
        member: &AnyRsAbstractable,
    ) -> Option<AddDefinitionToTraitFix> {
        todo!()
    }

    /// The trait member after which to insert the declaration of `member` if the members of
    /// the impl and of the trait are in the same order; `None` to append it.
    fn find_anchor(
        &self,
        db: &RoverDb,
        impl_: &PsiNode<RsImplItem>,
        trait_: &PsiNode<RsTraitItem>,
        member: &AnyRsAbstractable,
    ) -> Option<AnyRsAbstractable> {
        todo!()
    }

    /// Whether the generic arguments of `trait_ref` are all lifetimes or generic parameters:
    /// `impl Trait<T> for ...` is fine, `impl Trait<i32> for ...` is not.
    fn check_trait_ref(db: &RoverDb, trait_ref: &PsiNode<RsTraitRef>) -> bool {
        todo!()
    }

    /// Whether the signature of `member` mentions no generic parameter: `type Foo = T` and
    /// `fn foo() { ... T ... }` are fine, `fn foo(_: T)` and `const FOO: T = 0` are not.
    fn check_member(db: &RoverDb, member: &AnyRsAbstractable) -> bool {
        todo!()
    }

    /// Whether `path` resolves to a type or const parameter.
    fn is_generic(db: &RoverDb, path: &PsiNode<RsPath>) -> bool {
        todo!()
    }
}

impl RsQuickFixBase for AddDefinitionToTraitFix {
    type Element = AnyRsAbstractable;

    fn element(&self) -> &AnyRsAbstractable {
        &self.member
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.add.definition.to.trait", &[])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &AnyRsAbstractable) {
        todo!()
    }
}
