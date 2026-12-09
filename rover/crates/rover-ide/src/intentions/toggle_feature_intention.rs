//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/ToggleFeatureIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{AnyRsElement, PsiNode};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsLitExpr;
use rover_syntax::red::SyntaxToken;

use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;

/// Enables or disables the Cargo feature named in `#[cfg(feature = "...")]` at the caret.
#[derive(Debug, Clone, Copy, Default)]
pub struct ToggleFeatureIntention;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ToggleFeatureIntentionContext {
    pub feature_name: String,
    pub element: PsiNode<RsLitExpr>,
    /// The text of the intention, which says whether the feature gets enabled or disabled.
    pub text: String,
}

impl RsElementBaseIntentionAction for ToggleFeatureIntention {
    type Ctx = ToggleFeatureIntentionContext;

    fn text(&self) -> String {
        String::new()
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.Rust.ToggleFeatureIntention.family.name", &[])
    }

    fn text_for(&self, ctx: &ToggleFeatureIntentionContext) -> String {
        ctx.text.clone()
    }

    fn attribute_macro_handling_strategy(&self) -> InvokeInside {
        InvokeInside::MacroCall
    }

    fn function_like_macro_handling_strategy(&self) -> InvokeInside {
        InvokeInside::MacroCall
    }

    fn starts_in_write_action(&self) -> bool {
        false
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<ToggleFeatureIntentionContext> {
        todo!()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: ToggleFeatureIntentionContext) {
        todo!()
    }
}

impl ToggleFeatureIntention {
    /// Whether the feature `name` of the workspace package of `element` is enabled; `None` if
    /// the package is not a workspace member or has no such feature.
    fn is_cargo_feature_enabled(db: &RoverDb, element: &AnyRsElement, name: &str) -> Option<bool> {
        todo!()
    }
}
