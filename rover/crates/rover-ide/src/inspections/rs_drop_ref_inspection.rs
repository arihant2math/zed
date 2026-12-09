//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsDropRefInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::RsReferenceElement;
use rover_core::resolve::known_items::KnownItemsRsElementExt;
use rover_core::types::ExtensionsRsExprExt;
use rover_core::types::ty::TyKind;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsCallExpr, RsExpr};
use rover_syntax::red::SyntaxElement;

use crate::fixes::remove_ref_fix::RemoveRefFix;
use crate::framework::action::LocalQuickFix;
use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;

/// Checks for calls to `std::mem::drop` with a reference instead of an owned value. Analogue
/// of Clippy's `drop_ref`.
///
/// Quick fix: Use the owned value as the argument.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsDropRefInspection;

impl RsDropRefInspection {
    pub fn inspect_expr(
        &self,
        db: &RoverDb,
        expr: &PsiNode<RsCallExpr>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        let Some(call) = expr.try_syntax_node(db) else {
            return;
        };
        let Some(RsExpr::PathExpr(path_expr)) = call.expr() else {
            return;
        };
        let Some(function) = PsiNode::new(path_expr)
            .path(db)
            .and_then(|path| path.reference(db))
            .and_then(|reference| reference.resolve(db))
        else {
            return;
        };
        let Some(drop) = expr.known_items(db).drop_fn(db) else {
            return;
        };
        if function.node_key() != drop.node_key() {
            return;
        }

        let mut args = call
            .value_argument_list()
            .into_iter()
            .flat_map(|list| list.expr_list());
        let (Some(arg), None) = (args.next(), args.next()) else {
            return;
        };
        let arg = PsiNode::new(arg);

        if matches!(arg.type_(db).kind(), TyKind::Reference(_)) {
            let fixes: Vec<Box<dyn LocalQuickFix>> = RemoveRefFix::create_if_compatible(db, &arg)
                .into_iter()
                .map(|fix| Box::new(fix) as Box<dyn LocalQuickFix>)
                .collect();
            holder.register_problem(
                db,
                expr,
                RsBundle::message(
                    "inspection.message.call.to.std.mem.drop.with.reference.argument.dropping.reference.does.nothing",
                    &[],
                ),
                fixes,
            );
        }
    }
}

impl RsLocalInspectionTool for RsDropRefInspection {
    fn short_name(&self) -> &'static str {
        "RsDropRef"
    }

    fn display_name(&self) -> String {
        RsBundle::message("drop.reference", &[])
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        Visitor {
            inspection: self,
            holder,
        }
        .visit(db, element);
    }
}

struct Visitor<'a, 'h> {
    inspection: &'a RsDropRefInspection,
    holder: &'a mut RsProblemsHolder<'h>,
}

impl RsWithMacrosInspectionVisitor for Visitor<'_, '_> {
    fn visit_element(&mut self, db: &RoverDb, element: &SyntaxElement) {
        if let Some(call) = element
            .as_node()
            .and_then(|node| RsCallExpr::cast(node.clone()))
        {
            self.inspection
                .inspect_expr(db, &PsiNode::new(call), self.holder);
        }
    }
}
