//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve/ref/RsBinaryOpReferenceImpl.kt

use rover_base::text::TextRange;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsBinaryOp;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::psi::element::{AnyRsElement, PsiNode};
use crate::psi::ext::{
    AnyOverloadableBinaryOperator, BinaryOperator, BoolOp, OverloadableBinaryOperator,
    RsExprRsBinaryOpExt,
};
use crate::resolve::name_resolution::process_binary_op_variants;
use crate::resolve::processors::collect_resolve_variants;
use crate::resolve::ref_::rs_reference::RsReference;
use crate::resolve::ref_::rs_reference_base::RsReferenceBase;
use crate::resolve::ref_::rs_reference_cached::RsReferenceCached;
use crate::resolve::ref_::rs_resolve_cache::ResolveCacheDependency;
use crate::types::consts::const_::AssignmentOp;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsBinaryOpReferenceImpl {
    base: RsReferenceBase<RsBinaryOp>,
}

impl RsBinaryOpReferenceImpl {
    pub fn new(element: PsiNode<RsBinaryOp>) -> RsBinaryOpReferenceImpl {
        RsBinaryOpReferenceImpl {
            base: RsReferenceBase::new(element),
        }
    }

    pub fn element(&self) -> &PsiNode<RsBinaryOp> {
        &self.base.element
    }
}

impl RsReference for RsBinaryOpReferenceImpl {
    fn element(&self) -> AnyRsElement {
        self.base.element.clone().into()
    }

    fn multi_resolve(&self, db: &RoverDb) -> Vec<AnyRsElement> {
        self.cached_multi_resolve(db)
    }

    fn range_in_element(&self, db: &RoverDb) -> TextRange {
        self.base.range_in_element(db)
    }

    fn is_reference_to(&self, db: &RoverDb, element: &AnyRsElement) -> bool {
        self.base.is_reference_to(db, self, element)
    }

    fn handle_element_rename(&self, db: &RoverDb, editor: &mut SyntaxEditor, new_name: &str) {
        self.base.handle_element_rename(db, editor, new_name)
    }
}

impl RsReferenceCached for RsBinaryOpReferenceImpl {
    fn resolve_inner(&self, db: &RoverDb) -> Vec<AnyRsElement> {
        let element = &self.base.element;
        let Some(operator) = overloadable_operator(element.operator_type(db)) else {
            return Vec::new();
        };
        collect_resolve_variants(db, Some(operator.fn_name()), |processor| {
            process_binary_op_variants(db, element, operator, processor)
        })
    }

    fn cache_dependency(&self) -> ResolveCacheDependency {
        ResolveCacheDependency::LocalAndRustStructure
    }
}

fn overloadable_operator(operator: BinaryOperator) -> Option<AnyOverloadableBinaryOperator> {
    match operator {
        BinaryOperator::Arithmetic(op) => Some(AnyOverloadableBinaryOperator::Arithmetic(op)),
        BinaryOperator::Bool(BoolOp::Equality(op)) => {
            Some(AnyOverloadableBinaryOperator::Equality(op))
        }
        BinaryOperator::Bool(BoolOp::Comparison(op)) => {
            Some(AnyOverloadableBinaryOperator::Comparison(op))
        }
        BinaryOperator::Assignment(AssignmentOp::ArithmeticAssignment(op)) => {
            Some(AnyOverloadableBinaryOperator::ArithmeticAssignment(op))
        }
        BinaryOperator::Bool(BoolOp::Logic(_)) | BinaryOperator::Assignment(AssignmentOp::Eq) => {
            None
        }
    }
}
