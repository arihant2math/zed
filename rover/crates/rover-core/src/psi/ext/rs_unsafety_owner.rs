//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsUnsafetyOwner.kt

use rover_db::RoverDb;
use rover_syntax::red::SyntaxToken;

/// An element that can be marked `unsafe`: functions, traits and impls.
pub trait RsUnsafetyOwner {
    /// The `unsafe` keyword.
    fn unsafe_(&self, db: &RoverDb) -> Option<SyntaxToken>;

    fn is_unsafe(&self, db: &RoverDb) -> bool;
}
