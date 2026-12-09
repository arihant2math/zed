//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/schemas/MirLocalInfo.kt

use crate::mir::schemas::{MirBindingForm, MirClearCrossCrate};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum MirLocalInfo {
    User(MirClearCrossCrate<MirBindingForm>),
    StaticRef { is_thread_local: bool },
}
