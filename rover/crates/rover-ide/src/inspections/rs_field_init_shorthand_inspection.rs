//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsFieldInitShorthandInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsExpr, RsStructLiteralField};
use rover_syntax::red::SyntaxElement;

use crate::fixes::change_to_field_shorthand_fix::ChangeToFieldShorthandFix;
use crate::framework::annotator::{HighlightSeverity, ProblemHighlightType};
use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;

/// Suggests the field init shorthand for struct literal fields like `S { foo: foo }`.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsFieldInitShorthandInspection;

impl RsLocalInspectionTool for RsFieldInitShorthandInspection {
    fn short_name(&self) -> &'static str {
        "RsFieldInitShorthand"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.field.init.shorthand.display.name", &[])
    }

    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::WeakWarning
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
        let Some(field) = element
            .as_node()
            .and_then(|node| RsStructLiteralField::cast(node.clone()))
        else {
            return;
        };
        let Some(init) = field.expr() else {
            return;
        };
        let identifier = field.identifier();
        if !matches!(init, RsExpr::PathExpr(_))
            || Some(init.syntax().text()) != identifier.map(|it| it.text().to_owned())
        {
            return;
        }
        let field = PsiNode::new(field);
        self.holder.register_problem_with_highlight_type(
            db,
            &field,
            RsBundle::message("inspection.message.expression.can.be.simplified", &[]),
            ProblemHighlightType::WeakWarning,
            vec![Box::new(ChangeToFieldShorthandFix::new(field.clone()))],
        );
    }
}
