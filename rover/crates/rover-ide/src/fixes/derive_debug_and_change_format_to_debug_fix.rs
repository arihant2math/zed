//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/DeriveDebugAndChangeFormatToDebugFix.kt

use rover_base::ids::FileId;
use rover_base::text::TextRange;
use rover_core::macros::builtin::format_parser::FormatParameter;
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsExpr;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Derives `Debug` for the type of a format argument and changes its `{}` placeholder into
/// `{:?}`.
#[derive(Debug, Clone)]
pub struct DeriveDebugAndChangeFormatToDebugFix {
    expr: PsiNode<RsExpr>,
    text: String,
    file_id: FileId,
    argument: TextRange,
}

impl DeriveDebugAndChangeFormatToDebugFix {
    /// `parameter` is the value parameter of the format string `expr` is the argument of.
    pub fn new(
        db: &RoverDb,
        expr: PsiNode<RsExpr>,
        parameter: &FormatParameter,
    ) -> DeriveDebugAndChangeFormatToDebugFix {
        todo!()
    }
}

impl RsQuickFixBase for DeriveDebugAndChangeFormatToDebugFix {
    type Element = PsiNode<RsExpr>;

    fn element(&self) -> &PsiNode<RsExpr> {
        &self.expr
    }

    fn family_name(&self) -> String {
        self.text.clone()
    }

    fn text(&self) -> String {
        self.text.clone()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsExpr>) {
        todo!()
    }
}
