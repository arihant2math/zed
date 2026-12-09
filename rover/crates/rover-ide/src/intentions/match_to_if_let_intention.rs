//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/MatchToIfLetIntention.kt

use rover_base::bundle::RsBundle;
use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_core::psi::element::PsiNode;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::types::extensions::ExtensionsRsExprExt;
use rover_core::types::ty::TyKind;
use rover_db::RoverDb;
use rover_db::edit::PsiTransactionError;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsBlockExpr, RsExpr, RsMatchBody, RsMatchExpr};
use rover_syntax::red::{SyntaxElement, SyntaxToken};
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::formatter::settings::RsCodeStyleSettings;
use crate::formatter::{CodeStyleSettings, RsFormattingModelBuilder};
use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::framework::{CommonCodeStyleSettings, format_ranges};
use crate::intentions::RsElementBaseIntentionAction;
use crate::refactoring::ExtraxtExpressionUtilsExt;
use crate::utils::PsiModificationUtil;

/// Converts a `match` without guards into a chain of `if let ... else if let ... else`.
#[derive(Debug, Clone, Copy, Default)]
pub struct MatchToIfLetIntention;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MatchToIfLetIntentionContext {
    pub match_: PsiNode<RsMatchExpr>,
    pub match_target: PsiNode<RsExpr>,
    pub match_body: PsiNode<RsMatchBody>,
}

impl RsElementBaseIntentionAction for MatchToIfLetIntention {
    type Ctx = MatchToIfLetIntentionContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.convert.match.statement.to.if.let", &[])
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn attribute_macro_handling_strategy(&self) -> InvokeInside {
        InvokeInside::MacroCall
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        _editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<MatchToIfLetIntentionContext> {
        let match_expr = element.parent_ancestors().find_map(RsMatchExpr::cast)?;
        if match_expr.match_().as_ref() != Some(element) {
            return None;
        }
        let match_target = match_expr.expr()?;
        let match_body = match_expr.match_body()?;
        let mut arms = match_body.match_arm_list().peekable();
        arms.peek()?;
        if arms.any(|arm| arm.match_arm_guard().is_some() || arm.outer_attr_list().next().is_some())
        {
            return None;
        }

        if !PsiModificationUtil::can_replace(db, &SyntaxElement::Node(match_expr.syntax().clone()))
        {
            return None;
        }
        Some(MatchToIfLetIntentionContext {
            match_: PsiNode::new(match_expr),
            match_target: PsiNode::new(match_target),
            match_body: PsiNode::new(match_body),
        })
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: MatchToIfLetIntentionContext) {
        let db = ctx.db;
        let arms: Vec<_> = applicable
            .match_body
            .syntax_node(db)
            .match_arm_list()
            .collect();
        let Some(last_arm) = arms.last() else {
            return;
        };

        // else is required for `if` expressions if the resulting type is not ()
        let has_unit_type = applicable
            .match_
            .cast::<RsExpr>()
            .is_some_and(|expr| matches!(expr.type_(db).kind(), TyKind::Unit(_)));
        let last_arm_has_binding = last_arm
            .pat()
            .is_some_and(|pat| PsiNode::new(pat).find_binding(db).is_some());
        let last_arm_expr_empty = is_expr_empty(db, last_arm.expr().map(PsiNode::new).as_ref());
        let target_text = applicable.match_target.text(db);

        let mut text = String::new();
        let mut has_else_block = false;
        for (index, arm) in arms.iter().enumerate() {
            let Some(expr) = arm.expr() else {
                continue;
            };
            let pat_text = arm.pat().map(|pat| pat.syntax().text()).unwrap_or_default();

            let mut arm_text = format!("if let {pat_text} = {target_text}");
            if index == 0 {
                // First, nothing special
            } else if index == arms.len() - 1 {
                // Last, handle else block
                if has_unit_type && last_arm_expr_empty {
                    // We don't need an else block and the last arm is empty, skip it
                    break;
                } else if !last_arm_has_binding {
                    // We can coerce the last arm to an else block, because it has no bindings
                    arm_text = " else".to_owned();
                    has_else_block = true;
                } else {
                    arm_text = format!(" else {arm_text}");
                }
            } else {
                arm_text = format!(" else {arm_text}");
            }
            text.push_str(&arm_text);
            text.push(' ');

            let is_empty = is_expr_empty(db, Some(&PsiNode::new(expr.clone())));
            let inner_expr_text = if !has_unit_type && is_empty {
                "unreachable!()".to_owned()
            } else {
                match &expr {
                    RsExpr::BlockExpr(block_expr) => block_body_text(block_expr),
                    _ => expr.syntax().text(),
                }
            };
            text.push_str(&format!("{{\n    {inner_expr_text}\n}}"));
        }

        // We need to add an extra else arm in this case
        if !has_unit_type && !has_else_block {
            text.push_str(" else {\n    unreachable!()\n}");
        }

        let Some(if_let_expr) = RsPsiFactory::new().try_create_expression(&text) else {
            tracing::error!("cannot create an `if let` expression from `{text}`");
            return;
        };
        let match_syntax = applicable.match_.syntax(db);
        let Some(file_id) = match_syntax.file_id() else {
            return;
        };
        let start = match_syntax.text_range().start();
        let range = TextRange::at(start, if_let_expr.syntax().text_range().len());
        let mut editor = SyntaxEditor::new(match_syntax.clone());
        editor.replace(match_syntax, if_let_expr.syntax().clone());
        let result = ctx
            .add_syntax_edit(editor)
            .and_then(|()| ctx.commit())
            .and_then(|()| reformat(ctx, file_id, range));
        if let Err(error) = result {
            tracing::error!("cannot convert `match` to `if let`: {error}");
        }
    }
}

/// The text of the block of `block_expr` between its braces.
fn block_body_text(block_expr: &RsBlockExpr) -> String {
    let Some(block) = block_expr.block() else {
        return block_expr.syntax().text();
    };
    let text = block.syntax().text();
    let block_start = block.syntax().text_range().start();
    let start = block.lbrace().map_or(0, |lbrace| {
        offset_in(lbrace.text_range().start(), block_start) + 1
    });
    let end = block.rbrace().map_or(text.len(), |rbrace| {
        offset_in(rbrace.text_range().start(), block_start)
    });
    text.get(start..end).unwrap_or_default().trim().to_owned()
}

fn offset_in(offset: TextSize, parent_start: TextSize) -> usize {
    usize::from(offset - parent_start)
}

fn reformat(
    ctx: &mut ActionContext<'_>,
    file_id: FileId,
    range: TextRange,
) -> Result<(), PsiTransactionError> {
    let db = ctx.db;
    let (Some(root), Some(text)) = (db.rust_syntax(file_id), db.file_text(file_id)) else {
        return Ok(());
    };
    let settings = CodeStyleSettings::new(
        CommonCodeStyleSettings::default(),
        RsCodeStyleSettings::default(),
    );
    let model = RsFormattingModelBuilder.create_model(&root, &settings);
    let edit = format_ranges(&*model, &text, &[range], settings.common_settings());
    ctx.transaction.add_file_edit(file_id, edit)?;
    ctx.commit()
}

/// Whether `expr` is `()` or an empty block.
fn is_expr_empty(db: &RoverDb, expr: Option<&PsiNode<RsExpr>>) -> bool {
    let Some(expr) = expr else {
        return false;
    };
    match expr.syntax_node(db) {
        RsExpr::UnitExpr(_) => true,
        RsExpr::BlockExpr(block_expr) => block_expr
            .block()
            .is_some_and(|block| block.syntax().children().next().is_none()),
        _ => false,
    }
}
