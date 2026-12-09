//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/schemas/MirScalarInt.kt

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MirScalarInt {
    pub data: i64,
    pub size: u8,
}

impl MirScalarInt {
    pub fn new(data: i64, size: u8) -> MirScalarInt {
        MirScalarInt { data, size }
    }

    pub fn to_bits(self) -> i64 {
        self.data
    }
}
