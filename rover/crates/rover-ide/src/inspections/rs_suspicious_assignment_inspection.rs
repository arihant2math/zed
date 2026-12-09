//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsSuspiciousAssignmentInspection.kt

use rover_base::bundle::RsBundle;
use rover_base::text::{TextRange, TextSize};
use rover_core::psi::element::{PsiElement, PsiNode};
use rover_core::psi::ext::RsExprRsBinaryExprExt;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsBinaryExpr, RsExpr, RsUnaryExpr};
use rover_syntax::red::SyntaxElement;

use crate::fixes::substitute_text_fix::SubstituteTextFix;
use crate::framework::action::LocalQuickFix;
use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;

/// Checks for use of the non-existent `=*`, `=!` and `=-` operators that are probably typos
/// but can be compiled. Analogue of Clippy's `suspicious_assignment_formatting`.
///
/// Quick fix 1: Change `a =? b` to `a ?= b`
/// Quick fix 2: Change `a =? b` to `a = ?b`
#[derive(Debug, Clone, Copy, Default)]
pub struct RsSuspiciousAssignmentInspection;

/// Texts longer than this are abbreviated to [`LONG_TEXT_SUBST`] in the problem description.
const LONG_TEXT_THRESHOLD: usize = 10;
const LONG_TEXT_SUBST: &str = "..";

impl RsLocalInspectionTool for RsSuspiciousAssignmentInspection {
    fn short_name(&self) -> &'static str {
        "RsSuspiciousAssignment"
    }

    fn display_name(&self) -> String {
        RsBundle::message("suspicious.assignment", &[])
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
        let Some(expr) = element
            .as_node()
            .and_then(|node| RsBinaryExpr::cast(node.clone()))
            .map(PsiNode::new)
        else {
            return;
        };
        let operator = expr.operator(db);
        if operator.text() != "=" {
            return;
        }
        let Some(left) = expr.left(db) else {
            return;
        };
        let Some(unary_expr) = find_unary_expr(db, expr.right(db).as_ref()) else {
            return;
        };
        let Some(unary_body) = unary_expr.expr(db) else {
            return;
        };
        let Some(op) = unary_expr.text(db).chars().next() else {
            return;
        };
        let operator = SyntaxElement::Token(operator);
        let unary_expr_element = SyntaxElement::Node(unary_expr.syntax(db));
        let unary_body_element = SyntaxElement::Node(unary_body.syntax(db));
        if !(matches!(op, '-' | '*' | '!')
            && distance_to(&operator, &unary_expr_element) == 1
            && distance_to(&operator, &unary_body_element) > 2)
        {
            return;
        }

        // Here we have:
        // var =- 12 * (a + 108)
        // ^^^                   expr.left
        //     ^                 expr.operator
        //      ^^^^^^^^^^^^^^^^ expr.right
        //      ^^^^             unaryExpr
        //      ^                op
        //        ^^             unaryBody
        let u_expr_offset = unary_body.text_range().start() - left.text_range().start();
        let left_text = left.text(db);
        let left_compact = compact(&left_text);
        let expr_text = expr.text(db);
        let right = compact(&expr_text[usize::from(u_expr_offset)..]);
        let right2 = if right == LONG_TEXT_SUBST {
            format!("({op}{right})")
        } else {
            format!("{op}{right}")
        };
        let subst1 = format!("{left_compact} {op}= {right}");
        let subst2 = format!("{left_compact} = {right2}");
        let subst_range = TextRange::new(left.text_range().end(), unary_body.text_range().start());
        let fixes: Vec<Box<dyn LocalQuickFix>> = expr
            .containing_file(db)
            .into_iter()
            .flat_map(|file| {
                [
                    SubstituteTextFix::replace(
                        db,
                        RsBundle::message("intention.name.change.to3", &[&subst1]),
                        &file,
                        subst_range,
                        format!(" {op}= "),
                    ),
                    SubstituteTextFix::replace(
                        db,
                        RsBundle::message("intention.name.change.to2", &[&subst2]),
                        &file,
                        subst_range,
                        format!(" = {op}"),
                    ),
                ]
            })
            .flatten()
            .map(|fix| Box::new(fix) as Box<dyn LocalQuickFix>)
            .collect();
        self.holder.register_problem_with_range_in_element(
            db,
            &expr,
            TextRange::new(TextSize::of(left_text.as_str()), u_expr_offset),
            RsBundle::message(
                "inspection.message.suspicious.assignment.did.you.mean.or",
                &[&subst1, &subst2],
            ),
            fixes,
            false,
        );
    }
}

/// The distance between the start points of `element` and `other`.
fn distance_to(element: &SyntaxElement, other: &SyntaxElement) -> i64 {
    i64::from(u32::from(other.text_range().start()))
        - i64::from(u32::from(element.text_range().start()))
}

fn compact(text: &str) -> &str {
    if text.chars().count() <= LONG_TEXT_THRESHOLD {
        text
    } else {
        LONG_TEXT_SUBST
    }
}

/// The first unary expression on the left side of `el`.
fn find_unary_expr(db: &RoverDb, el: Option<&PsiNode<RsExpr>>) -> Option<PsiNode<RsUnaryExpr>> {
    let el = el?;
    if let Some(unary) = el.cast::<RsUnaryExpr>() {
        return Some(unary);
    }
    let binary = el.cast::<RsBinaryExpr>()?;
    find_unary_expr(db, binary.left(db).as_ref())
}
