//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/schemas/MirSwitchTargets.kt

use std::fmt;
use std::iter::{Copied, Zip};
use std::slice;

pub trait MirSwitchTargets<BB>: fmt::Debug + Send + Sync {
    fn values(&self) -> &[i64];

    /// The targets for `values`, followed by the `otherwise` target.
    fn targets(&self) -> &[BB];

    fn otherwise(&self) -> &BB {
        self.targets()
            .last()
            .expect("invariant: switch targets end with the otherwise target")
    }

    /// The pairs of values and their targets, without the `otherwise` target.
    fn iter(&self) -> Zip<Copied<slice::Iter<'_, i64>>, slice::Iter<'_, BB>> {
        self.values().iter().copied().zip(self.targets())
    }
}
