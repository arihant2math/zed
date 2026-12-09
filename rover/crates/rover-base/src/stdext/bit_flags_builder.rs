//! Ported from intellij-rust: src/main/kotlin/org/rust/stdext/BitFlagsBuilder.kt

use crate::stdext::collections::make_bit_mask;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Limit {
    Byte,
    Int,
}

impl Limit {
    pub const fn bits(self) -> u32 {
        match self {
            Limit::Byte => 8,
            Limit::Int => 32,
        }
    }
}

/// Allocates consecutive single-bit masks, optionally continuing after the bits of a previous
/// builder. Usable in constant contexts, where exceeding the limit is a compile-time error:
///
/// ```
/// use rover_base::stdext::{BitFlagsBuilder, Limit};
///
/// const FLAGS: (u32, u32) = {
///     let mut builder = BitFlagsBuilder::new(Limit::Byte);
///     (builder.next_bit_mask(), builder.next_bit_mask())
/// };
/// assert_eq!(FLAGS, (1, 2));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BitFlagsBuilder {
    limit: Limit,
    counter: u32,
}

impl BitFlagsBuilder {
    pub const fn new(limit: Limit) -> BitFlagsBuilder {
        BitFlagsBuilder { limit, counter: 0 }
    }

    pub const fn from_prev(prev_builder: &BitFlagsBuilder, limit: Limit) -> BitFlagsBuilder {
        BitFlagsBuilder {
            limit,
            counter: prev_builder.counter,
        }
    }

    /// Panics once all bits of the limit are allocated.
    pub const fn next_bit_mask(&mut self) -> u32 {
        let next_bit = self.counter;
        assert!(next_bit < self.limit.bits(), "Bitmask index out of limit!");
        self.counter += 1;
        make_bit_mask(next_bit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn continues_previous_builder() {
        let mut base = BitFlagsBuilder::new(Limit::Byte);
        assert_eq!(base.next_bit_mask(), 0b1);
        assert_eq!(base.next_bit_mask(), 0b10);
        let mut derived = BitFlagsBuilder::from_prev(&base, Limit::Byte);
        assert_eq!(derived.next_bit_mask(), 0b100);
        for _ in 3..8 {
            derived.next_bit_mask();
        }
        assert!(std::panic::catch_unwind(move || derived.next_bit_mask()).is_err());
    }
}
