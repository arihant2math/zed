//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/RsShowMacroExpansionIntentions.kt

use rover_base::bundle::RsBundle;
use rover_core::macros::RsExpandedElementSyntaxTokenExt;
use rover_core::macros::errors::GetMacroExpansionError;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::psi::ext::{
    AnyRsPossibleMacroCall, PsiElementExt, RsPossibleMacroCallPsiElementExt,
};
use rover_db::RoverDb;
use rover_syntax::red::SyntaxToken;

use crate::actions::macro_expansion::{
    MacroExpansionViewDetails, expand_macro_for_view_with_progress, show_macro_expansion_error,
    show_macro_expansion_popup,
};
use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;

/// Shows the expansion of the macro call (or attribute macro) at the caret, available on the path
/// and the `!` of a macro call.
///
/// Implementors implement [`RsElementBaseIntentionAction`] with
/// `Ctx = AnyRsPossibleMacroCall`, delegating to this trait and handling macro calls themselves.
/// Tests override [`RsShowMacroExpansionIntentionBase::show_expansion`] to capture the
/// expansion.
pub trait RsShowMacroExpansionIntentionBase: Send + Sync {
    fn expand_recursively(&self) -> bool;

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        _editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<AnyRsPossibleMacroCall> {
        let possibly_expanded_element = element.find_expansion_element_or_self(db);
        let element_node = PsiNode::new(RsNode::from(possibly_expanded_element.parent()?));
        let macro_call = element_node.context_macro_call(db)?;

        let is_valid_context = match &macro_call {
            AnyRsPossibleMacroCall::MacroCall(call) => {
                let is_path_context = call
                    .path(db)
                    .is_some_and(|path| path.is_context_of(db, &element_node));
                is_path_context
                    || call.syntax_node(db).excl().as_ref() == Some(&possibly_expanded_element)
            }
            AnyRsPossibleMacroCall::MetaItem(_) => true,
        };
        is_valid_context.then_some(macro_call)
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: AnyRsPossibleMacroCall) {
        match expand_macro_for_view_with_progress(ctx.db, &applicable, self.expand_recursively()) {
            Ok(expansion_details) => self.show_expansion(ctx, expansion_details),
            Err(error) => self.show_error(ctx, error),
        }
    }

    /// Overridable to avoid actually creating a view, e.g. in tests.
    fn show_expansion(
        &self,
        ctx: &mut ActionContext<'_>,
        expansion_details: MacroExpansionViewDetails,
    ) {
        let db = ctx.db;
        let Some(editor) = ctx.editor() else {
            tracing::warn!("cannot show `{}`: no editor", expansion_details.title);
            return;
        };
        if let Some(view) = show_macro_expansion_popup(db, editor, &expansion_details) {
            tracing::debug!("{}:\n{}", view.title, view.text);
        }
    }

    fn show_error(&self, ctx: &mut ActionContext<'_>, error: GetMacroExpansionError) {
        match ctx.editor() {
            Some(editor) => show_macro_expansion_error(editor, &error),
            None => tracing::warn!("{}", error.to_user_viewable_message()),
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct RsShowRecursiveMacroExpansionIntention;

impl RsShowMacroExpansionIntentionBase for RsShowRecursiveMacroExpansionIntention {
    fn expand_recursively(&self) -> bool {
        true
    }
}

impl RsElementBaseIntentionAction for RsShowRecursiveMacroExpansionIntention {
    type Ctx = AnyRsPossibleMacroCall;

    fn text(&self) -> String {
        RsBundle::message("intention.name.show.recursive.macro.expansion", &[])
    }

    fn family_name(&self) -> String {
        RsElementBaseIntentionAction::text(self)
    }

    fn attribute_macro_handling_strategy(&self) -> InvokeInside {
        InvokeInside::MacroCall
    }

    fn function_like_macro_handling_strategy(&self) -> InvokeInside {
        InvokeInside::MacroCall
    }

    /// Expanding shows progress, which can't happen in a write action.
    fn starts_in_write_action(&self) -> bool {
        false
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<AnyRsPossibleMacroCall> {
        RsShowMacroExpansionIntentionBase::find_applicable_context(self, db, editor, element)
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: AnyRsPossibleMacroCall) {
        RsShowMacroExpansionIntentionBase::invoke(self, ctx, applicable)
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct RsShowSingleStepMacroExpansionIntention;

impl RsShowMacroExpansionIntentionBase for RsShowSingleStepMacroExpansionIntention {
    fn expand_recursively(&self) -> bool {
        false
    }
}

impl RsElementBaseIntentionAction for RsShowSingleStepMacroExpansionIntention {
    type Ctx = AnyRsPossibleMacroCall;

    fn text(&self) -> String {
        RsBundle::message("intention.name.show.single.step.macro.expansion", &[])
    }

    fn family_name(&self) -> String {
        RsElementBaseIntentionAction::text(self)
    }

    fn attribute_macro_handling_strategy(&self) -> InvokeInside {
        InvokeInside::MacroCall
    }

    fn function_like_macro_handling_strategy(&self) -> InvokeInside {
        InvokeInside::MacroCall
    }

    /// Expanding shows progress, which can't happen in a write action.
    fn starts_in_write_action(&self) -> bool {
        false
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<AnyRsPossibleMacroCall> {
        RsShowMacroExpansionIntentionBase::find_applicable_context(self, db, editor, element)
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: AnyRsPossibleMacroCall) {
        RsShowMacroExpansionIntentionBase::invoke(self, ctx, applicable)
    }
}
