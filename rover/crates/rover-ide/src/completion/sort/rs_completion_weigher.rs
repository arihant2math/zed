//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/sort/RsCompletionWeigher.kt

use crate::framework::completion::LookupElement;

/// A value returned from [`RsCompletionWeigher::weigh`].
///
/// Values are sorted in ascending order, i.e. `false` before `true`, and smaller numbers
/// (e.g. upper enum variants) before bigger ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RsCompletionWeight {
    Bool(bool),
    Int(i32),
}

/// A weigher for Rust completion variants.
///
/// See [`RS_COMPLETION_WEIGHERS`](crate::completion::sort::RS_COMPLETION_WEIGHERS).
pub trait RsCompletionWeigher: Send + Sync {
    /// Returned values are sorted in ascending order, i.e.
    /// - `0`, `1`, `2`,
    /// - `false`, `true`,
    /// - upper enum variants before bottom ones.
    ///
    /// Note that any value returned from `weigh` is automatically added as an "element feature"
    /// in ML-Assisted Completion (identified by [`id`](Self::id)).
    fn weigh(&self, element: &LookupElement) -> RsCompletionWeight;

    /// Identifies the weigher when comparing completion sorters, and the value returned from
    /// [`weigh`](Self::weigh) when it is used as an "element feature" in ML-Assisted Completion.
    fn id(&self) -> &str;
}
