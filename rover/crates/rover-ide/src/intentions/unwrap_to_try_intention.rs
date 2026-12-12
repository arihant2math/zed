//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/UnwrapToTryIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::{RsMethodOrFieldExt, RsReferenceElementBase};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsMethodCall;
use rover_syntax::red::{SyntaxElement, SyntaxToken};
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::framework::action::ActionContext;
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;
use crate::utils::PsiModificationUtil;

/// Replaces `x.unwrap()` with `x?`.
#[derive(Debug, Clone, Copy, Default)]
pub struct UnwrapToTryIntention;

impl RsElementBaseIntentionAction for UnwrapToTryIntention {
    type Ctx = PsiNode<RsMethodCall>;

    fn text(&self) -> String {
        RsBundle::message("intention.name.replace.unwrap.with.try", &[])
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        _editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<PsiNode<RsMethodCall>> {
        let method_call = PsiNode::new(element.parent_ancestors().find_map(RsMethodCall::cast)?);
        let syntax = method_call.syntax_node(db);
        let is_appropriate_method = method_call.reference_name(db).as_deref() == Some("unwrap")
            && syntax.type_argument_list().is_none()
            && syntax
                .value_argument_list()
                .is_none_or(|arguments| arguments.expr_list().next().is_none())
            && PsiModificationUtil::can_replace(
                db,
                &SyntaxElement::Node(method_call.parent_dot_expr(db).syntax(db)),
            );
        is_appropriate_method.then_some(method_call)
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: PsiNode<RsMethodCall>) {
        let db = ctx.db;
        let try_element =
            RsPsiFactory::new().create_try_expression(&applicable.receiver(db).syntax_node(db));
        let old = applicable.parent_dot_expr(db).syntax(db);
        let mut editor = SyntaxEditor::new(old.clone());
        editor.replace(old, try_element.syntax().clone());
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot replace `unwrap` with `?`: {error}");
        }
    }
}
