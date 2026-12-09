//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/RsShowMacroExpansionIntentions.kt

use rover_base::bundle::RsBundle;
use rover_core::macros::errors::GetMacroExpansionError;
use rover_core::psi::ext::AnyRsPossibleMacroCall;
use rover_db::RoverDb;
use rover_syntax::red::SyntaxToken;

use crate::actions::macro_expansion::MacroExpansionViewDetails;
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
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<AnyRsPossibleMacroCall> {
        todo!()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: AnyRsPossibleMacroCall) {
        todo!()
    }

    fn show_expansion(
        &self,
        ctx: &mut ActionContext<'_>,
        expansion_details: MacroExpansionViewDetails,
    ) {
        todo!()
    }

    fn show_error(&self, ctx: &mut ActionContext<'_>, error: GetMacroExpansionError) {
        todo!()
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
