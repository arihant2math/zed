//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/ConvertToUnsuffixedIntegerFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsLitExpr;
use rover_syntax::literal::{RsLitExprExt, RsLiteralKindKind};
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Replaces a literal with the unsuffixed integer of the same value.
#[derive(Debug, Clone)]
pub struct ConvertToUnsuffixedIntegerFix {
    element: PsiNode<RsLitExpr>,
    text: String,
}

impl ConvertToUnsuffixedIntegerFix {
    /// The fix for `element` if its value is an integer. `text_template` is the text of the fix
    /// with `%s` standing for the integer.
    pub fn create_if_compatible(
        db: &RoverDb,
        element: &PsiNode<RsLitExpr>,
        text_template: &str,
    ) -> Option<ConvertToUnsuffixedIntegerFix> {
        let integer = ConvertToUnsuffixedIntegerFix::convert_to_unsuffixed_integer(db, element)?;
        Some(ConvertToUnsuffixedIntegerFix {
            element: element.clone(),
            text: text_template.replacen("%s", &integer, 1),
        })
    }

    /// The value of a literal as an unsuffixed integer: integers as they are, floats truncated,
    /// strings and chars if they hold an integer.
    fn convert_to_unsuffixed_integer(db: &RoverDb, element: &PsiNode<RsLitExpr>) -> Option<String> {
        let literal = element.try_syntax_node(db)?;
        let kind = literal.kind()?;
        let value = match kind.kind {
            RsLiteralKindKind::Integer => kind.integer_value(),
            RsLiteralKindKind::Boolean => None,
            RsLiteralKindKind::Float => kind.float_value().map(|value| value as i64),
            RsLiteralKindKind::String { .. } | RsLiteralKindKind::Char { .. } => {
                kind.text_value()?.parse::<i64>().ok()
            }
        }?;
        Some(value.to_string())
    }
}

impl RsQuickFixBase for ConvertToUnsuffixedIntegerFix {
    type Element = PsiNode<RsLitExpr>;

    fn element(&self) -> &PsiNode<RsLitExpr> {
        &self.element
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.convert.to.unsuffixed.integer", &[])
    }

    fn text(&self) -> String {
        self.text.clone()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsLitExpr>) {
        let Some(integer) =
            ConvertToUnsuffixedIntegerFix::convert_to_unsuffixed_integer(ctx.db, element)
        else {
            return;
        };
        let Some(literal) = element.try_syntax_node(ctx.db) else {
            return;
        };
        let new_expr = RsPsiFactory::new().create_expression(&integer);
        let mut editor = SyntaxEditor::new(literal.syntax().clone());
        editor.replace(literal.syntax().clone(), new_expr.syntax().clone());
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot convert the literal: {error}");
        }
    }
}
