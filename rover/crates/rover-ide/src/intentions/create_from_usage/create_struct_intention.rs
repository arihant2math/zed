//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/createFromUsage/CreateStructIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{AnyRsMod, PsiNode};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsStructItem, RsStructLiteral};
use rover_syntax::red::SyntaxToken;
use smol_str::SmolStr;

use crate::framework::{ActionContext, Editor, RsElementBaseIntentionAction};
use crate::utils::PsiInsertionPlace;

#[derive(Debug, Clone, Copy, Default)]
pub struct CreateStructIntention;

pub struct CreateStructIntentionContext {
    pub name: SmolStr,
    pub struct_literal: PsiNode<RsStructLiteral>,
    pub target_mod: AnyRsMod,
    pub place: PsiInsertionPlace,
}

impl RsElementBaseIntentionAction for CreateStructIntention {
    type Ctx = CreateStructIntentionContext;

    fn text(&self) -> String {
        self.family_name()
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.create.struct", &[])
    }

    fn text_for(&self, ctx: &CreateStructIntentionContext) -> String {
        RsBundle::message("intention.name.create.struct", &[&ctx.name.as_str()])
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<CreateStructIntentionContext> {
        todo!()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: CreateStructIntentionContext) {
        todo!()
    }
}

impl CreateStructIntention {
    fn build_struct(
        db: &RoverDb,
        ctx: &CreateStructIntentionContext,
    ) -> Option<PsiNode<RsStructItem>> {
        todo!()
    }

    pub fn generate_fields(
        db: &RoverDb,
        struct_literal: &PsiNode<RsStructLiteral>,
        visibility: &str,
    ) -> String {
        todo!()
    }
}
