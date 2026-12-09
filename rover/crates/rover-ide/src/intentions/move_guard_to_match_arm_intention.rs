//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/MoveGuardToMatchArmIntention.kt

use rover_base::bundle::RsBundle;
use rover_base::text::TextSize;
use rover_core::psi::element::PsiNode;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsExpr, RsMatchArm, RsMatchArmGuard};
use rover_syntax::red::{SyntaxElement, SyntaxToken};
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::framework::editor_ext::EditorExt;
use crate::intentions::RsElementBaseIntentionAction;
use crate::utils::PsiModificationUtil;

/// Moves the guard of a match arm into an `if` around the arm body.
#[derive(Debug, Clone, Copy, Default)]
pub struct MoveGuardToMatchArmIntention;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MoveGuardToMatchArmIntentionContext {
    pub guard: PsiNode<RsMatchArmGuard>,
    pub guard_expr: PsiNode<RsExpr>,
    pub arm_body: PsiNode<RsExpr>,
}

impl RsElementBaseIntentionAction for MoveGuardToMatchArmIntention {
    type Ctx = MoveGuardToMatchArmIntentionContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.move.guard.inside.match.arm", &[])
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
    ) -> Option<MoveGuardToMatchArmIntentionContext> {
        let guard = element.parent_ancestors().find_map(RsMatchArmGuard::cast)?;
        // TODO: support `if let` guards
        if guard.expr().is_some_and(|expr| {
            expr.syntax()
                .descendants()
                .any(|node| node.kind() == SyntaxKind::LET_EXPR.raw())
        }) {
            return None;
        }
        let guard_expr = guard.expr()?;
        let arm_body = RsMatchArm::cast(guard.syntax().parent()?)?.expr()?;
        if !PsiModificationUtil::can_replace_all(
            db,
            &[
                SyntaxElement::Node(guard.syntax().clone()),
                SyntaxElement::Node(arm_body.syntax().clone()),
            ],
        ) {
            return None;
        }
        Some(MoveGuardToMatchArmIntentionContext {
            guard: PsiNode::new(guard),
            guard_expr: PsiNode::new(guard_expr),
            arm_body: PsiNode::new(arm_body),
        })
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: MoveGuardToMatchArmIntentionContext) {
        let db = ctx.db;
        let MoveGuardToMatchArmIntentionContext {
            guard,
            guard_expr,
            arm_body,
        } = applicable;
        let guard_syntax = guard.syntax(db);
        let old_arm_body = arm_body.syntax(db);
        let caret_offset_in_guard = ctx.editor().map(|editor| {
            editor
                .caret_offset()
                .checked_sub(guard_syntax.text_range().start())
        });
        let (Some(guard_expr), Some(old_arm_body_expr)) = (
            RsExpr::cast(guard_expr.syntax(db)),
            RsExpr::cast(old_arm_body.clone()),
        ) else {
            return;
        };
        let new_arm_body =
            RsPsiFactory::new().create_if_expression(&guard_expr, &old_arm_body_expr);

        // The guard is removed together with the whitespace before it
        let removed_start = guard_syntax
            .prev_sibling_or_token()
            .filter(|it| it.kind() == SyntaxKind::WHITE_SPACE.raw())
            .map_or(guard_syntax.text_range().start(), |it| {
                it.text_range().start()
            });
        let removed_len = guard_syntax.text_range().end() - removed_start;
        let new_arm_body_offset = old_arm_body.text_range().start() - removed_len;

        let mut editor = SyntaxEditor::new(guard_syntax.clone());
        editor.replace(old_arm_body, new_arm_body.syntax().clone());
        if let Some(whitespace) = guard_syntax
            .prev_sibling_or_token()
            .filter(|it| it.kind() == SyntaxKind::WHITE_SPACE.raw())
        {
            editor.delete(whitespace);
        }
        editor.delete(guard_syntax);
        if let Err(error) = ctx.add_syntax_edit(editor).and_then(|()| ctx.commit()) {
            tracing::error!("cannot move the match arm guard: {error}");
            return;
        }

        if let (Some(editor), Some(caret_offset_in_guard)) = (ctx.editor(), caret_offset_in_guard) {
            let offset = new_arm_body_offset + caret_offset_in_guard.unwrap_or(TextSize::new(0));
            editor.move_caret_to_offset_with_context(db, &arm_body, offset);
        }
    }
}
