//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/createFromUsage/CreateEnumVariantIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsEnumItem, RsEnumVariant, RsPath};
use rover_syntax::red::SyntaxToken;
use smol_str::SmolStr;

use crate::framework::{ActionContext, Editor, RsElementBaseIntentionAction};
use crate::utils::PsiInsertionPlace;

#[derive(Debug, Clone, Copy, Default)]
pub struct CreateEnumVariantIntention;

pub struct CreateEnumVariantIntentionContext {
    pub path: PsiNode<RsPath>,
    pub enum_: PsiNode<RsEnumItem>,
    pub name: SmolStr,
    pub place: PsiInsertionPlace,
    pub comma_place: Option<PsiInsertionPlace>,
}

impl RsElementBaseIntentionAction for CreateEnumVariantIntention {
    type Ctx = CreateEnumVariantIntentionContext;

    fn text(&self) -> String {
        self.family_name()
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.create.enum.variant", &[])
    }

    fn text_for(&self, ctx: &CreateEnumVariantIntentionContext) -> String {
        RsBundle::message("intention.name.create.enum.variant", &[&ctx.name.as_str()])
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<CreateEnumVariantIntentionContext> {
        todo!()
    }

    fn invoke(
        &self,
        ctx: &mut ActionContext<'_>,
        applicable: CreateEnumVariantIntentionContext,
    ) {
        todo!()
    }
}

impl CreateEnumVariantIntention {
    fn generate_fields(db: &RoverDb, path: &PsiNode<RsPath>) -> String {
        todo!()
    }
}

fn has_trailing_comma(db: &RoverDb, variant: &PsiNode<RsEnumVariant>) -> bool {
    todo!()
}
