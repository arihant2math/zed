//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/schemas/MirCategory.kt

use crate::mir::schemas::MirRvalueFunc;
use crate::thir::{ThirExpr, ThirExprKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MirCategory {
    Place,
    Constant,
    Rvalue(MirRvalueFunc),
}

impl MirCategory {
    // https://github.com/rust-lang/rust/blob/f7b831ac8a897273f78b9f47165cf8e54066ce4b/compiler/rustc_mir_build/src/build/expr/category.rs#L34
    pub fn of(element: &ThirExpr) -> Option<MirCategory> {
        match &element.kind {
            ThirExprKind::Deref { .. }
            | ThirExprKind::Field { .. }
            | ThirExprKind::Index { .. }
            | ThirExprKind::UpvarRef { .. }
            | ThirExprKind::VarRef { .. }
            | ThirExprKind::PlaceTypeAscription { .. }
            | ThirExprKind::ValueTypeAscription { .. } => Some(MirCategory::Place),

            ThirExprKind::ConstBlock { .. }
            | ThirExprKind::Literal { .. }
            | ThirExprKind::NonHirLiteral { .. }
            | ThirExprKind::ZstLiteral { .. }
            | ThirExprKind::ConstParam { .. }
            | ThirExprKind::StaticRef { .. }
            | ThirExprKind::NamedConst { .. } => Some(MirCategory::Constant),

            ThirExprKind::Array { .. }
            | ThirExprKind::Tuple { .. }
            | ThirExprKind::Closure { .. }
            | ThirExprKind::Unary { .. }
            | ThirExprKind::Binary { .. }
            | ThirExprKind::Box { .. }
            | ThirExprKind::Cast { .. }
            | ThirExprKind::Pointer { .. }
            | ThirExprKind::Repeat { .. }
            | ThirExprKind::Assign { .. }
            | ThirExprKind::AssignOp { .. }
            | ThirExprKind::ThreadLocalRef { .. }
            | ThirExprKind::OffsetOf { .. } => Some(MirCategory::Rvalue(MirRvalueFunc::AsRvalue)),

            ThirExprKind::Logical { .. }
            | ThirExprKind::Match { .. }
            | ThirExprKind::If { .. }
            | ThirExprKind::Let { .. }
            | ThirExprKind::NeverToAny { .. }
            | ThirExprKind::Use { .. }
            | ThirExprKind::Adt { .. }
            | ThirExprKind::Borrow { .. }
            | ThirExprKind::AddressOf { .. }
            | ThirExprKind::Yield { .. }
            | ThirExprKind::Call { .. }
            | ThirExprKind::InlineAsm { .. }
            | ThirExprKind::Loop { .. }
            | ThirExprKind::Block { .. }
            | ThirExprKind::Break { .. }
            | ThirExprKind::Continue { .. }
            | ThirExprKind::Return { .. } => Some(MirCategory::Rvalue(MirRvalueFunc::Into)),

            ThirExprKind::Scope { .. } => None,
        }
    }
}
