//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/RemoveVariableFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{PsiElement, PsiNode};
use rover_core::psi::ext::{RsElementExt, RsExprExt, RsPatBindingExt};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsLetDecl, RsPatBinding, RsPatIdent};
use rover_syntax::red::SyntaxElement;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Removes a variable. Its initializer is kept as an expression statement if it may have side
/// effects.
#[derive(Debug, Clone)]
pub struct RemoveVariableFix {
    binding: PsiNode<RsPatBinding>,
    binding_name: String,
}

impl RemoveVariableFix {
    pub fn new(binding: PsiNode<RsPatBinding>, binding_name: String) -> RemoveVariableFix {
        RemoveVariableFix {
            binding,
            binding_name,
        }
    }
}

impl RsQuickFixBase for RemoveVariableFix {
    type Element = PsiNode<RsPatBinding>;

    fn element(&self) -> &PsiNode<RsPatBinding> {
        &self.binding
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.remove.variable", &[])
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.remove.variable", &[&self.binding_name])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsPatBinding>) {
        let Some(pat_ident) = element.top_level_pattern(ctx.db).cast::<RsPatIdent>() else {
            return;
        };
        delete_variable(ctx, &pat_ident);
    }
}

/// Deletes the `let` declaration of `pat`, keeping its initializer if it has side effects.
fn delete_variable(ctx: &mut ActionContext<'_>, pat: &PsiNode<RsPatIdent>) {
    let db = ctx.db;
    let Some(decl) = pat.ancestor_strict::<PsiNode<RsLetDecl>>(db) else {
        return;
    };
    let let_decl = decl.syntax_node(db);
    let mut editor = SyntaxEditor::new(decl.syntax(db));

    match let_decl.expr() {
        Some(expr) if PsiNode::new(expr.clone()).has_side_effects(db) => {
            let factory = RsPsiFactory::new();
            let expr_text = expr.syntax().text();
            let replacement = if let_decl.semicolon().is_some() {
                factory
                    .try_create_expr_stmt_with_semicolon(&expr_text)
                    .map(|stmt| stmt.syntax().clone())
            } else {
                None
            };
            let replacement = match replacement {
                Some(stmt) => stmt,
                None => match factory.try_create_expression(&expr_text) {
                    Some(expr) => expr.syntax().clone(),
                    None => return,
                },
            };
            editor.replace(decl.syntax(db), replacement);
        }
        _ => delete_statement(db, &mut editor, &decl),
    }
    if let Err(error) = ctx.add_syntax_edit(editor) {
        tracing::error!("cannot remove the variable: {error}");
    }
}

/// Deletes `decl` with the whitespace before it, and the whitespace after it if it is the only
/// content of its block.
fn delete_statement(db: &RoverDb, editor: &mut SyntaxEditor, decl: &PsiNode<RsLetDecl>) {
    let skip_whitespace = |element: Option<SyntaxElement>, next: bool| {
        let mut element = element;
        while let Some(current) = element {
            if current.kind() != SyntaxKind::WHITE_SPACE.raw() {
                return Some(current);
            }
            element = if next {
                current.next_sibling_or_token()
            } else {
                current.prev_sibling_or_token()
            };
        }
        None
    };
    let node = SyntaxElement::from(decl.syntax(db));
    let is_only_content = skip_whitespace(node.prev_sibling_or_token(), false)
        .is_some_and(|prev| prev.kind() == SyntaxKind::LBRACE.raw())
        && skip_whitespace(node.next_sibling_or_token(), true)
            .is_some_and(|next| next.kind() == SyntaxKind::RBRACE.raw());
    if is_only_content
        && let Some(whitespace) = node.next_sibling_or_token()
        && whitespace.kind() == SyntaxKind::WHITE_SPACE.raw()
    {
        editor.delete(whitespace);
    }
    decl.delete_with_previous_whitespace(db, editor);
}
