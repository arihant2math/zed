//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/schemas/MirConstant.kt

use rover_syntax::generated::nodes::RsConstant;

use crate::mir::schemas::{MirConstValue, MirSpan};
use crate::psi::element::PsiNode;
use crate::types::ty::Ty;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MirConstant {
    pub span: MirSpan,
    pub kind: MirConstantKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum MirConstantKind {
    Value { const_value: MirConstValue, ty: Ty },
    Unevaluated { def: PsiNode<RsConstant>, ty: Ty },
}

impl MirConstant {
    pub fn value(const_value: MirConstValue, ty: Ty, span: MirSpan) -> MirConstant {
        MirConstant {
            span,
            kind: MirConstantKind::Value { const_value, ty },
        }
    }

    pub fn unevaluated(def: PsiNode<RsConstant>, ty: Ty, span: MirSpan) -> MirConstant {
        MirConstant {
            span,
            kind: MirConstantKind::Unevaluated { def, ty },
        }
    }

    pub fn zero_sized(ty: Ty, span: MirSpan) -> MirConstant {
        MirConstant::value(MirConstValue::ZeroSized, ty, span)
    }

    pub fn ty(&self) -> &Ty {
        match &self.kind {
            MirConstantKind::Value { ty, .. } | MirConstantKind::Unevaluated { ty, .. } => ty,
        }
    }
}
