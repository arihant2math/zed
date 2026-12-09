//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/DeriveDebugAndChangeFormatToDebugFix.kt

use rover_base::bundle::RsBundle;
use rover_base::ids::FileId;
use rover_base::text::TextRange;
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::{PsiElementExt, RsNamedElement};
use rover_core::types::ExtensionsRsExprExt;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsExpr;
use rover_syntax::text_edit::TextEdit;

use crate::annotator::format::{FormatParameter, ImplTyExt};
use crate::fixes::derive_traits_fix::DeriveTraitsFix;
use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Derives `Debug` for the type of a format argument and changes its `{}` placeholder into
/// `{:?}`.
#[derive(Debug, Clone)]
pub struct DeriveDebugAndChangeFormatToDebugFix {
    expr: PsiNode<RsExpr>,
    text: String,
    file_id: Option<FileId>,
    argument: TextRange,
}

impl DeriveDebugAndChangeFormatToDebugFix {
    /// `parameter` is the value parameter of the format string `expr` is the argument of.
    pub fn new(
        db: &RoverDb,
        expr: PsiNode<RsExpr>,
        parameter: &FormatParameter,
    ) -> DeriveDebugAndChangeFormatToDebugFix {
        let name = expr
            .type_(db)
            .base_type()
            .and_then(|item| item.name(db))
            .unwrap_or_default();
        let text = RsBundle::message(
            "intention.name.derive.debug.and.replace.display.to.debug",
            &[&name],
        );
        DeriveDebugAndChangeFormatToDebugFix {
            file_id: expr.file_id(),
            expr,
            text,
            argument: parameter.range(),
        }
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
        let Some(adt) = element.type_(ctx.db).base_type() else {
            return;
        };
        let adt = adt.find_preview_copy_if_needed(ctx.db);
        let Some(file_id) = self.file_id else {
            return;
        };
        let edit = TextEdit::replace(self.argument, "{:?}");
        if let Err(error) = ctx.transaction.add_file_edit(file_id, edit) {
            tracing::error!("cannot change the format parameter: {error}");
            return;
        }
        DeriveTraitsFix::invoke(ctx, &adt, "Debug");
    }
}
