//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsMissingElseInspection.kt

use std::iter;

use rover_base::bundle::RsBundle;
use rover_base::text::TextRange;
use rover_core::psi::element::{PsiElement, PsiNode, RsNode};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsExprStmt, RsIfExpr};
use rover_syntax::red::SyntaxElement;
use rover_syntax::token_type::RS_COMMENTS;

use crate::fixes::substitute_text_fix::SubstituteTextFix;
use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;

/// Checks for potentially missing `else`s. A partial analogue of Clippy's
/// `suspicious_else_formatting`.
///
/// Quick fix: Change to `else if`
#[derive(Debug, Clone, Copy, Default)]
pub struct RsMissingElseInspection;

impl RsLocalInspectionTool for RsMissingElseInspection {
    fn short_name(&self) -> &'static str {
        "RsMissingElse"
    }

    fn display_name(&self) -> String {
        RsBundle::message("missing.else", &[])
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        Visitor { holder }.visit(db, element);
    }
}

struct Visitor<'a, 'h> {
    holder: &'a mut RsProblemsHolder<'h>,
}

impl RsWithMacrosInspectionVisitor for Visitor<'_, '_> {
    fn visit_element(&mut self, db: &RoverDb, element: &SyntaxElement) {
        let Some(stmt) = element
            .as_node()
            .and_then(|node| RsExprStmt::cast(node.clone()))
        else {
            return;
        };
        let stmt = stmt.syntax();
        let Some(first_if) = extract_if(Some(element)) else {
            return;
        };
        let next = iter::successors(
            stmt.next_sibling_or_token(),
            SyntaxElement::next_sibling_or_token,
        )
        .find(|sibling| {
            let kind = sibling.kind();
            let is_inline_space = (kind == SyntaxKind::WHITE_SPACE.raw()
                || RS_COMMENTS.contains(kind))
                && !sibling.text().contains('\n');
            !is_inline_space
        });
        let Some(next_if) = extract_if(next.as_ref()) else {
            return;
        };
        let Some(condition_expr) = next_if
            .try_syntax_node(db)
            .and_then(|it| it.condition())
            .and_then(|it| it.expr())
        else {
            return;
        };
        let Some(parent) = stmt.parent() else {
            return;
        };
        let first_if_range = first_if.text_range();
        let range_start =
            stmt.text_range().start() - parent.text_range().start() + first_if_range.len();
        let range_len = condition_expr.syntax().text_range().start() - first_if_range.end();
        let Some(file) = next_if.containing_file(db) else {
            return;
        };
        let Some(fix) = SubstituteTextFix::insert(
            db,
            RsBundle::message("intention.name.change.to.else.if", &[]),
            &file,
            next_if.text_range().start(),
            "else ".to_owned(),
        ) else {
            return;
        };
        let parent = PsiNode::new(RsNode::from(parent));
        self.holder.register_problem_with_range_in_element(
            db,
            &parent,
            TextRange::at(range_start, range_len),
            RsBundle::message("inspection.message.suspicious.if.did.you.mean.else.if", &[]),
            vec![Box::new(fix)],
            false,
        );
    }
}

/// The `if` expression `element` is, or starts with if it is an expression statement.
fn extract_if(element: Option<&SyntaxElement>) -> Option<PsiNode<RsIfExpr>> {
    let node = element?.as_node()?;
    if let Some(if_expr) = RsIfExpr::cast(node.clone()) {
        Some(PsiNode::new(if_expr))
    } else if RsExprStmt::can_cast(node.kind()) {
        extract_if(node.first_child_or_token().as_ref())
    } else {
        None
    }
}
