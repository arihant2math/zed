//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/AddDeriveIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::AnyRsStructOrEnumItemElement;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsOuterAttr;
use rover_syntax::red::SyntaxToken;

use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;

#[derive(Debug, Clone, Copy, Default)]
pub struct AddDeriveIntention;

#[derive(Debug, Clone)]
pub struct AddDeriveIntentionContext {
    pub item: AnyRsStructOrEnumItemElement,
    pub item_start: SyntaxToken,
}

impl RsElementBaseIntentionAction for AddDeriveIntention {
    type Ctx = AddDeriveIntentionContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.add.derive.clause", &[])
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.name.add.derive.clause", &[])
    }

    fn attribute_macro_handling_strategy(&self) -> InvokeInside {
        InvokeInside::MacroCall
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<AddDeriveIntentionContext> {
        todo!()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: AddDeriveIntentionContext) {
        todo!()
    }
}

impl AddDeriveIntention {
    fn find_or_create_derive_attr(
        ctx: &mut ActionContext<'_>,
        item: &AnyRsStructOrEnumItemElement,
        keyword: &SyntaxToken,
    ) -> PsiNode<RsOuterAttr> {
        todo!()
    }

    fn move_caret(ctx: &mut ActionContext<'_>, derive_attr: &PsiNode<RsOuterAttr>) {
        todo!()
    }
}
