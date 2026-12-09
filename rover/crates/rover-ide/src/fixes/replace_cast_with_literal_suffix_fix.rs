//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/ReplaceCastWithLiteralSuffixFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsCastExpr;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Replaces a cast of a literal, `1 as u8`, with the suffixed literal `1u8`.
#[derive(Debug, Clone)]
pub struct ReplaceCastWithLiteralSuffixFix {
    element: PsiNode<RsCastExpr>,
    fix_text: String,
}

impl ReplaceCastWithLiteralSuffixFix {
    pub fn new(db: &RoverDb, element: PsiNode<RsCastExpr>) -> ReplaceCastWithLiteralSuffixFix {
        let fix_text = ReplaceCastWithLiteralSuffixFix::fix_text(db, &element);
        ReplaceCastWithLiteralSuffixFix { element, fix_text }
    }

    /// "Replace with `<expr><type>`".
    fn fix_text(db: &RoverDb, element: &PsiNode<RsCastExpr>) -> String {
        let (expr_text, type_text) = cast_texts(db, element);
        RsBundle::message("intention.name.replace.with.0.1", &[&expr_text, &type_text])
    }
}

impl RsQuickFixBase for ReplaceCastWithLiteralSuffixFix {
    type Element = PsiNode<RsCastExpr>;

    fn element(&self) -> &PsiNode<RsCastExpr> {
        &self.element
    }

    fn family_name(&self) -> String {
        RsBundle::message(
            "intention.family.name.replace.cast.with.literal.suffix",
            &[],
        )
    }

    fn text(&self) -> String {
        self.fix_text.clone()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsCastExpr>) {
        let db = ctx.db;
        let (expr_text, type_text) = cast_texts(db, element);
        let Some(literal) =
            RsPsiFactory::new().try_create_expression(&format!("{expr_text}{type_text}"))
        else {
            return;
        };
        let mut editor = SyntaxEditor::new(element.syntax(db));
        editor.replace(element.syntax(db), literal.syntax().clone());
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot replace the cast with a literal suffix: {error}");
        }
    }
}

/// The texts of the operand and of the type of `cast`.
fn cast_texts(db: &RoverDb, cast: &PsiNode<RsCastExpr>) -> (String, String) {
    let cast = cast.syntax_node(db);
    let text_of = |node: Option<&rover_syntax::red::SyntaxNode>| {
        node.map(|node| node.text()).unwrap_or_default()
    };
    (
        text_of(cast.expr().as_ref().map(AstNode::syntax)),
        text_of(cast.type_reference().as_ref().map(AstNode::syntax)),
    )
}
