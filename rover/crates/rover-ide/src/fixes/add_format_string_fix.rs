//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/AddFormatStringFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_syntax::generated::nodes::RsMacroCall;

use crate::framework::action::{ActionContext, LocalQuickFix};

/// Adds a format string `"{} {}"` with a placeholder for each argument at
/// `format_string_position` of a format macro call.
#[derive(Debug, Clone)]
pub struct AddFormatStringFix {
    call: PsiNode<RsMacroCall>,
    format_string_position: usize,
}

impl AddFormatStringFix {
    pub fn new(call: PsiNode<RsMacroCall>, format_string_position: usize) -> AddFormatStringFix {
        AddFormatStringFix {
            call,
            format_string_position,
        }
    }
}

impl LocalQuickFix for AddFormatStringFix {
    fn name(&self) -> String {
        RsBundle::message("intention.name.add.format.string", &[])
    }

    fn family_name(&self) -> String {
        self.name()
    }

    fn apply(&self, ctx: &mut ActionContext<'_>) {
        todo!()
    }
}
