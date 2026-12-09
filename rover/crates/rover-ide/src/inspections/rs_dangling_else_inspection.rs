//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsDanglingElseInspection.kt

use std::iter;

use rover_base::bundle::RsBundle;
use rover_base::text::{TextRange, TextSize};
use rover_core::psi::element::{PsiElement, PsiNode};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsElseBranch;
use rover_syntax::red::SyntaxElement;
use rover_syntax::token_type::RS_COMMENTS;

use crate::fixes::substitute_text_fix::SubstituteTextFix;
use crate::framework::action::LocalQuickFix;
use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;

/// Detects `else if` statements broken by new lines. A partial analogue of Clippy's
/// `suspicious_else_formatting` lint.
///
/// Quick fix 1: Remove `else`
/// Quick fix 2: Join `else if`
#[derive(Debug, Clone, Copy, Default)]
pub struct RsDanglingElseInspection;

impl RsLocalInspectionTool for RsDanglingElseInspection {
    fn short_name(&self) -> &'static str {
        "RsDanglingElse"
    }

    fn display_name(&self) -> String {
        RsBundle::message("dangling.else", &[])
    }

    fn is_syntax_only(&self) -> bool {
        true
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
        let Some(branch) = element
            .as_node()
            .and_then(|node| RsElseBranch::cast(node.clone()))
        else {
            return;
        };
        let Some(else_token) = branch.else_() else {
            return;
        };
        let else_el = SyntaxElement::Token(else_token);
        let Some(break_el) = right_siblings(&else_el)
            .find(|it| !(is_whitespace_or_comment(it) && !it.text().contains('\n')))
        else {
            return;
        };
        let Some(if_el) =
            right_siblings(&break_el).find(|it| it.kind() == SyntaxKind::IF_EXPR.raw())
        else {
            return;
        };

        let expr = PsiNode::new(branch.clone());
        let Some(file) = expr.containing_file(db) else {
            return;
        };
        let branch_range = branch.syntax().text_range();
        let else_range = else_el.text_range();
        let else_range = match branch.syntax().prev_sibling_or_token() {
            Some(prev) if prev.kind() == SyntaxKind::WHITE_SPACE.raw() => {
                else_range.cover(prev.text_range())
            }
            _ => else_range,
        };
        let if_start = if_el.text_range().start();
        let problem_range = TextRange::up_to(if_start - branch_range.start() + TextSize::new(2));

        let fixes: Vec<Box<dyn LocalQuickFix>> = [
            SubstituteTextFix::delete(
                db,
                RsBundle::message("intention.name.remove.else", &[]),
                &file,
                else_range,
            ),
            SubstituteTextFix::replace(
                db,
                RsBundle::message("intention.name.join.else.if", &[]),
                &file,
                TextRange::new(else_el.text_range().end(), if_start),
                " ".to_owned(),
            ),
        ]
        .into_iter()
        .flatten()
        .map(|fix| Box::new(fix) as Box<dyn LocalQuickFix>)
        .collect();
        self.holder.register_problem_with_range_in_element(
            db,
            &expr,
            problem_range,
            RsBundle::message("inspection.message.suspicious.else.if.formatting", &[]),
            fixes,
            false,
        );
    }
}

/// The siblings following `element`.
fn right_siblings(element: &SyntaxElement) -> impl Iterator<Item = SyntaxElement> {
    iter::successors(
        element.next_sibling_or_token(),
        SyntaxElement::next_sibling_or_token,
    )
}

fn is_whitespace_or_comment(element: &SyntaxElement) -> bool {
    let kind = element.kind();
    kind == SyntaxKind::WHITE_SPACE.raw() || RS_COMMENTS.contains(kind)
}
