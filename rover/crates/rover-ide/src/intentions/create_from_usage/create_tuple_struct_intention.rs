//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/createFromUsage/CreateTupleStructIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{AnyRsMod, PsiNode};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsCallExpr, RsStructItem};
use rover_syntax::red::SyntaxToken;
use smol_str::SmolStr;

use crate::framework::{ActionContext, Editor, RsElementBaseIntentionAction};
use crate::utils::PsiInsertionPlace;

#[derive(Debug, Clone, Copy, Default)]
pub struct CreateTupleStructIntention;

pub struct CreateTupleStructIntentionContext {
    pub name: SmolStr,
    pub call: PsiNode<RsCallExpr>,
    pub target_mod: AnyRsMod,
    pub place: PsiInsertionPlace,
}

impl RsElementBaseIntentionAction for CreateTupleStructIntention {
    type Ctx = CreateTupleStructIntentionContext;

    fn text(&self) -> String {
        self.family_name()
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.create.tuple.struct", &[])
    }

    fn text_for(&self, ctx: &CreateTupleStructIntentionContext) -> String {
        RsBundle::message("intention.name.create.tuple.struct", &[&ctx.name.as_str()])
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<CreateTupleStructIntentionContext> {
        todo!()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: CreateTupleStructIntentionContext) {
        todo!()
    }
}

impl CreateTupleStructIntention {
    fn build_struct(
        db: &RoverDb,
        ctx: &CreateTupleStructIntentionContext,
    ) -> Option<PsiNode<RsStructItem>> {
        todo!()
    }

    pub fn generate_fields(db: &RoverDb, call: &PsiNode<RsCallExpr>, visibility: &str) -> String {
        todo!()
    }
}
