//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/ReplaceIncDecOperatorFix.kt

use rover_base::bundle::RsBundle;
use rover_db::RoverDb;
use rover_syntax::red::{SyntaxElement, SyntaxNode};

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Replaces `a++`, `++a`, `a--` and `--a` statements with `a += 1` or `a -= 1`.
#[derive(Debug, Clone)]
pub struct ReplaceIncDecOperatorFix {
    operator: SyntaxElement,
    replacement: &'static str,
}

impl ReplaceIncDecOperatorFix {
    /// The fix for `operator`, an increment, a decrement or a minus, if it is the operator of an
    /// expression statement without attributes.
    pub fn create(db: &RoverDb, operator: &SyntaxElement) -> Option<ReplaceIncDecOperatorFix> {
        todo!()
    }
}

impl RsQuickFixBase for ReplaceIncDecOperatorFix {
    type Element = SyntaxElement;

    fn element(&self) -> &SyntaxElement {
        &self.operator
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.replace.inc.dec.operator", &[&self.replacement])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &SyntaxElement) {
        todo!()
    }
}

/// Whether `element` is a unary minus expression.
fn is_negation(element: Option<&SyntaxNode>) -> bool {
    todo!()
}
