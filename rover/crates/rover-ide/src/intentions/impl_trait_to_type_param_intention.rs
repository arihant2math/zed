//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/ImplTraitToTypeParamIntention.kt

use rover_base::bundle::RsBundle;
use rover_base::openapiext::Testmark;
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsFunction, RsTraitType};
use rover_syntax::red::SyntaxToken;

use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;

/// Replaces an `impl Trait` parameter type with a new type parameter `T: Trait`.
#[derive(Debug, Clone, Copy, Default)]
pub struct ImplTraitToTypeParamIntention;

impl ImplTraitToTypeParamIntention {
    pub const OUTER_IMPL_TEST_MARK: Testmark =
        Testmark::new("ImplTraitToTypeParamIntention.OuterImplTestMark");
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ImplTraitToTypeParamIntentionContext {
    pub arg_type: PsiNode<RsTraitType>,
    pub fn_signature: PsiNode<RsFunction>,
}

impl RsElementBaseIntentionAction for ImplTraitToTypeParamIntention {
    type Ctx = ImplTraitToTypeParamIntentionContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.convert.impl.trait.to.type.parameter", &[])
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn attribute_macro_handling_strategy(&self) -> InvokeInside {
        InvokeInside::MacroCall
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<ImplTraitToTypeParamIntentionContext> {
        todo!()
    }

    fn invoke(
        &self,
        ctx: &mut ActionContext<'_>,
        applicable: ImplTraitToTypeParamIntentionContext,
    ) {
        todo!()
    }
}
