//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/schemas/MirBindingForm.kt

use crate::mir::schemas::MirVarBindingForm;
use crate::thir::ImplicitSelfKind;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum MirBindingForm {
    Var(MirVarBindingForm),
    ReferenceForGuard,
    ImplicitSelf(ImplicitSelfKind),
}
