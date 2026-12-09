//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/RemovePolyBoundFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::RsElementExt;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsPolybound;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::fixes::remove_generic_arguments::apply_and_reformat_changes;
use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Removes a bound together with the `+` next to it.
#[derive(Debug, Clone)]
pub struct RemovePolyBoundFix {
    bound: PsiNode<RsPolybound>,
    bound_name: String,
}

impl RemovePolyBoundFix {
    pub fn new(bound: PsiNode<RsPolybound>, bound_name: String) -> RemovePolyBoundFix {
        RemovePolyBoundFix { bound, bound_name }
    }

    /// The fix named after the text of `bound` in backticks.
    pub fn with_bound_text(db: &RoverDb, bound: PsiNode<RsPolybound>) -> RemovePolyBoundFix {
        let bound_name = format!("`{}`", bound.text(db));
        RemovePolyBoundFix::new(bound, bound_name)
    }
}

impl RsQuickFixBase for RemovePolyBoundFix {
    type Element = PsiNode<RsPolybound>;

    fn element(&self) -> &PsiNode<RsPolybound> {
        &self.bound
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.remove.bound", &[])
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.remove.bound", &[&self.bound_name])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, bound: &PsiNode<RsPolybound>) {
        let mut editor = SyntaxEditor::new(bound.syntax(ctx.db));
        bound.delete_with_surrounding_plus(ctx.db, &mut editor);
        if let Err(error) = apply_and_reformat_changes(ctx, editor) {
            tracing::error!("cannot remove bound: {error}");
        }
    }
}
