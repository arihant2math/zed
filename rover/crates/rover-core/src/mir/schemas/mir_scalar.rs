//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/schemas/MirScalar.kt

use crate::mir::schemas::MirScalarInt;

// https://github.com/rust-lang/rust/blob/f7b831ac8a897273f78b9f47165cf8e54066ce4b/compiler/rustc_middle/src/mir/interpret/value.rs#L114
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MirScalar {
    Int(MirScalarInt),
}

impl MirScalar {
    pub fn from_boolean(value: bool) -> MirScalar {
        MirScalar::Int(MirScalarInt::new(i64::from(value), 0))
    }

    pub fn from_long(value: i64, size: u8) -> MirScalar {
        MirScalar::Int(MirScalarInt::new(value, size))
    }

    pub fn try_to_int(self) -> Option<MirScalarInt> {
        match self {
            MirScalar::Int(scalar_int) => Some(scalar_int),
        }
    }

    pub fn to_bits(self) -> i64 {
        match self {
            MirScalar::Int(scalar_int) => scalar_int.to_bits(),
        }
    }

    pub fn to_bool(self) -> bool {
        match self.to_bits() {
            0 => false,
            1 => true,
            bits => {
                tracing::error!("Cannot translate {bits} to bool");
                true
            }
        }
    }
}
