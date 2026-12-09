//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/schemas/MirBindingMode.kt

use rover_db::RoverDb;

use crate::mir::RsBindingModeWrapper;
use crate::types::ty::Mutability;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MirBindingMode {
    BindByReference(Mutability),
    BindByValue(Mutability),
}

impl MirBindingMode {
    pub fn from(db: &RoverDb, rs_binding_mode: &RsBindingModeWrapper) -> MirBindingMode {
        let mutability = rs_binding_mode.mutability(db);
        if rs_binding_mode.ref_(db).is_none() {
            MirBindingMode::BindByValue(mutability)
        } else {
            MirBindingMode::BindByReference(mutability)
        }
    }
}
