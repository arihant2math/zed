//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/search/RsReadWriteAccessDetector.kt

use rover_core::psi::element::{FromPsiNode, PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{
    AnyRsFieldDecl, AssignmentOp, BinaryOperator, RsExprRsBinaryExprExt, RsMethodOrFieldExt,
    RsUnaryExprExt,
};
use rover_core::resolve::ref_::RsReference;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{
    RsBinaryExpr, RsExpr, RsFieldLookup, RsPatBinding, RsPath, RsPathExpr, RsStructLiteralField,
    RsUnaryExpr,
};

use crate::framework::ReadWriteAccess;

#[derive(Debug, Clone, Copy, Default)]
pub struct RsReadWriteAccessDetector;

impl RsReadWriteAccessDetector {
    pub fn is_read_write_accessible(&self, element: &PsiNode<RsNode>) -> bool {
        PsiNode::<RsPatBinding>::from_psi_node(element.clone()).is_some()
            || AnyRsFieldDecl::from_psi_node(element.clone()).is_some()
    }

    pub fn get_reference_access(
        &self,
        db: &RoverDb,
        _referenced_element: &PsiNode<RsNode>,
        reference: &dyn RsReference,
    ) -> ReadWriteAccess {
        self.get_expression_access(db, &reference.element().psi())
    }

    pub fn get_expression_access(
        &self,
        db: &RoverDb,
        element: &PsiNode<RsNode>,
    ) -> ReadWriteAccess {
        let expr = if let Some(expr) = PsiNode::<RsExpr>::from_psi_node(element.clone()) {
            expr
        } else if let Some(path) = PsiNode::<RsPath>::from_psi_node(element.clone()) {
            let Some(path_expr) = path
                .parent(db)
                .and_then(PsiNode::<RsPathExpr>::from_psi_node)
            else {
                return ReadWriteAccess::Read;
            };
            PsiNode::<RsExpr>::from_psi_node(path_expr.psi())
                .expect("invariant: a path expression is an expression")
        } else if let Some(lookup) = PsiNode::<RsFieldLookup>::from_psi_node(element.clone()) {
            let dot_expr = lookup.parent_dot_expr(db);
            PsiNode::<RsExpr>::from_psi_node(dot_expr.psi())
                .expect("invariant: a dot expression is an expression")
        } else if PsiNode::<RsStructLiteralField>::from_psi_node(element.clone()).is_some() {
            return ReadWriteAccess::Write;
        } else {
            return ReadWriteAccess::Read;
        };

        let Some(context) = expr.context(db) else {
            return ReadWriteAccess::Read;
        };
        if let Some(binary) = PsiNode::<RsBinaryExpr>::from_psi_node(context.clone()) {
            if binary.left(db).as_ref() == Some(&expr) {
                match binary.operator_type(db) {
                    BinaryOperator::Assignment(AssignmentOp::Eq) => ReadWriteAccess::Write,
                    BinaryOperator::Assignment(AssignmentOp::ArithmeticAssignment(_)) => {
                        ReadWriteAccess::ReadWrite
                    }
                    _ => ReadWriteAccess::Read,
                }
            } else {
                ReadWriteAccess::Read
            }
        } else if PsiNode::<RsUnaryExpr>::from_psi_node(context.clone())
            .is_some_and(|unary| unary.is_dereference(db))
        {
            self.get_expression_access(db, &context)
        } else {
            ReadWriteAccess::Read
        }
    }

    pub fn is_declaration_write_access(&self, _element: &PsiNode<RsNode>) -> bool {
        false
    }
}
