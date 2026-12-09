//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/AddPatRestFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::psi::ext::PsiElementSyntaxElementExt;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsPatStruct, RsPatTupleStruct};
use rover_syntax::red::SyntaxElement;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::fixes::add_remaining_arms_fix::apply_and_reformat;
use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Adds `..` at the end of a struct or tuple struct pattern.
#[derive(Debug, Clone)]
pub struct AddPatRestFix {
    element: PsiNode<RsNode>,
}

impl AddPatRestFix {
    pub fn new(element: PsiNode<RsNode>) -> AddPatRestFix {
        AddPatRestFix { element }
    }
}

impl RsQuickFixBase for AddPatRestFix {
    type Element = PsiNode<RsNode>;

    fn element(&self) -> &PsiNode<RsNode> {
        &self.element
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.add", &[])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsNode>) {
        let db = ctx.db;
        let (pat, l_brace_or_paren, r_brace_or_paren) =
            if let Some(pat) = element.cast::<RsPatStruct>() {
                let pat = pat.syntax_node(db);
                let braces = (pat.lbrace(), pat.rbrace());
                (pat.syntax().clone(), braces.0, braces.1)
            } else if let Some(pat) = element.cast::<RsPatTupleStruct>() {
                let pat = pat.syntax_node(db);
                let parens = (pat.lparen(), pat.rparen());
                (pat.syntax().clone(), parens.0, parens.1)
            } else {
                return;
            };
        let (Some(l_brace_or_paren), Some(r_brace_or_paren)) = (l_brace_or_paren, r_brace_or_paren)
        else {
            return;
        };
        let Some(last_sibling) =
            SyntaxElement::Token(r_brace_or_paren).get_prev_non_comment_sibling()
        else {
            return;
        };

        let psi_factory = RsPsiFactory::new();
        let mut editor = SyntaxEditor::new(pat);
        let pat_rest = SyntaxElement::Node(psi_factory.create_pat_rest().syntax().clone());
        if last_sibling.kind() == SyntaxKind::COMMA.raw()
            || last_sibling == SyntaxElement::Token(l_brace_or_paren)
        {
            editor.insert_after(last_sibling, pat_rest);
        } else {
            let comma = SyntaxElement::Token(psi_factory.create_comma());
            editor.insert_all_after(last_sibling, vec![comma, pat_rest]);
        }
        if let Err(error) = apply_and_reformat(ctx, editor) {
            tracing::error!("cannot add `..` to a pattern: {error}");
        }
    }
}
