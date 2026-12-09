//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/AddImplTraitIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{AnyRsElement, PsiNode};
use rover_core::psi::ext::AnyRsStructOrEnumItemElement;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsImplItem;
use rover_syntax::red::SyntaxToken;

use crate::framework::action::ActionContext;
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;
use crate::utils::PsiInsertionPlace;

/// Adds `impl Trait for Type {}` after a struct or an enum, lets the user choose the trait in a
/// template and then generates the missing members of the trait.
#[derive(Debug, Clone, Copy, Default)]
pub struct AddImplTraitIntention;

pub struct AddImplTraitIntentionContext {
    pub type_: AnyRsStructOrEnumItemElement,
    pub type_name: String,
    pub place_for_impl: PsiInsertionPlace,
}

impl RsElementBaseIntentionAction for AddImplTraitIntention {
    type Ctx = AddImplTraitIntentionContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.implement.trait", &[])
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<AddImplTraitIntentionContext> {
        todo!()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: AddImplTraitIntentionContext) {
        todo!()
    }
}

impl AddImplTraitIntention {
    fn after_trait_name_entered(ctx: &mut ActionContext<'_>, impl_: &PsiNode<RsImplItem>) {
        todo!()
    }

    fn show_generic_arguments_template(
        ctx: &mut ActionContext<'_>,
        impl_: &PsiNode<RsImplItem>,
        inserted_generic_arguments: Option<Vec<AnyRsElement>>,
    ) {
        todo!()
    }
}
