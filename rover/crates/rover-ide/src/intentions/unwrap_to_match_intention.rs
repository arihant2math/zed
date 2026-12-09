//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/UnwrapToMatchIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsEnumItem, RsMethodCall};
use rover_syntax::red::SyntaxToken;

use crate::framework::action::ActionContext;
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;

/// Replaces `x.unwrap()` on an `Option` or a `Result` with a `match` that keeps the value and
/// leaves `todo!()` in the other arm.
#[derive(Debug, Clone, Copy, Default)]
pub struct UnwrapToMatchIntention;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct UnwrapToMatchIntentionContext {
    pub method_call: PsiNode<RsMethodCall>,
    pub receiver_type: ReceiverType,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReceiverType {
    Option,
    Result,
}

impl ReceiverType {
    /// The arm extracting the value.
    pub fn value_branch(self) -> &'static str {
        match self {
            ReceiverType::Option => "Some(x) => x",
            ReceiverType::Result => "Ok(x) => x",
        }
    }

    /// The pattern of the arm without a value.
    pub fn non_value_matcher(self) -> &'static str {
        match self {
            ReceiverType::Option => "None",
            ReceiverType::Result => "Err(_)",
        }
    }
}

impl RsElementBaseIntentionAction for UnwrapToMatchIntention {
    type Ctx = UnwrapToMatchIntentionContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.replace.unwrap.with.match", &[])
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<UnwrapToMatchIntentionContext> {
        todo!()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: UnwrapToMatchIntentionContext) {
        todo!()
    }
}

impl UnwrapToMatchIntention {
    /// `Option` or `Result` if `item` is the respective lang item of the standard library.
    fn get_receiver_type(db: &RoverDb, item: &PsiNode<RsEnumItem>) -> Option<ReceiverType> {
        todo!()
    }
}
