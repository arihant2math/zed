//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsExtraSemicolonInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::dfa::ExitPoint;
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::AnyRsFunctionOrLambda;
use rover_core::types::ExtensionsRsTypeReferenceExt;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsFunction;
use rover_syntax::red::SyntaxElement;

use crate::fixes::remove_semicolon_fix::RemoveSemicolonFix;
use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;

/// Suggests to remove a semicolon in situations like
///
/// ```text
/// fn foo() -> i32 { 92; }
/// ```
#[derive(Debug, Clone, Copy, Default)]
pub struct RsExtraSemicolonInspection;

impl RsLocalInspectionTool for RsExtraSemicolonInspection {
    fn short_name(&self) -> &'static str {
        "RsExtraSemicolon"
    }

    fn display_name(&self) -> String {
        RsBundle::message("extra.semicolon", &[])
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
        let Some(function) = element
            .as_node()
            .and_then(|node| RsFunction::cast(node.clone()))
        else {
            return;
        };
        let function = PsiNode::new(function);
        let Some(ret_type) = function
            .ret_type(db)
            .and_then(|ret_type| ret_type.type_reference(db))
        else {
            return;
        };
        if ret_type.norm_type(db).is_unit() {
            return;
        }
        let ret_type_text = ret_type.text(db);
        ExitPoint::process_rs_function_or_lambda(
            db,
            &AnyRsFunctionOrLambda::Function(function),
            &mut |exit_point| {
                if let ExitPoint::InvalidTailStatement { stmt } = exit_point {
                    self.holder.register_problem(
                        db,
                        &stmt,
                        RsBundle::message(
                            "inspection.message.function.returns.instead",
                            &[&ret_type_text],
                        ),
                        vec![Box::new(RemoveSemicolonFix::new(stmt.clone()))],
                    );
                }
            },
        );
    }
}
