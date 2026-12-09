//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/UnwrapConstructorIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{FromPsiNode, PsiElement, PsiNode};
use rover_core::psi::ext::{AnyRsFieldsOwner, RsReferenceElement};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsCallExpr, RsExpr};
use rover_syntax::red::SyntaxToken;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::framework::action::ActionContext;
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;
use crate::utils::PsiModificationUtil;

/// Replaces a call of an enum variant or tuple struct constructor with its single argument:
/// `Some(x)` becomes `x`.
#[derive(Debug, Clone, Copy, Default)]
pub struct UnwrapConstructorIntention;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct UnwrapConstructorIntentionContext {
    pub call: PsiNode<RsCallExpr>,
    pub argument: PsiNode<RsExpr>,
    /// The text of the intention, which mentions the constructor.
    pub text: String,
}

impl RsElementBaseIntentionAction for UnwrapConstructorIntention {
    type Ctx = UnwrapConstructorIntentionContext;

    fn text(&self) -> String {
        String::new()
    }

    fn family_name(&self) -> String {
        RsBundle::message(
            "intention.family.name.unwrap.enum.or.tuple.struct.constructor.from.expression",
            &[],
        )
    }

    fn text_for(&self, ctx: &UnwrapConstructorIntentionContext) -> String {
        ctx.text.clone()
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        _editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<UnwrapConstructorIntentionContext> {
        let call = element.parent_ancestors().find_map(RsCallExpr::cast)?;
        let mut arguments = call.value_argument_list()?.expr_list();
        let argument = arguments.next().filter(|_| arguments.next().is_none())?;

        let RsExpr::PathExpr(expr) = call.expr()? else {
            return None;
        };
        let path = PsiNode::new(expr.path()?);
        let resolved = RsReferenceElement::reference(&path, db)?.resolve(db)?;
        AnyRsFieldsOwner::from_psi_node(resolved.psi())?;

        let call = PsiNode::new(call);
        if !PsiModificationUtil::can_replace(db, &call.syntax(db).into()) {
            return None;
        }

        Some(UnwrapConstructorIntentionContext {
            call,
            argument: PsiNode::new(argument),
            text: RsBundle::message(
                "intention.name.unwrap.from.expression",
                &[&expr.syntax().text()],
            ),
        })
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: UnwrapConstructorIntentionContext) {
        let db = ctx.db;
        let call = applicable.call.syntax(db);
        let mut editor = SyntaxEditor::new(call.root());
        let argument = applicable.argument.syntax_node(db).clone_subtree();
        editor.replace(call, argument.syntax().clone());
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot unwrap the constructor: {error}");
        }
    }
}
