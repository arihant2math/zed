//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/actions/RsMoveLeftRightHandler.kt

use rover_db::RoverDb;
use rover_syntax::red::SyntaxNode;

/// Provides the elements that "Move Element Left/Right" swaps: arguments, parameters, tuple
/// elements, bounds, use group members and similar comma-separated lists.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsMoveLeftRightHandler;

impl RsMoveLeftRightHandler {
    /// The sub-elements of `element` that can be moved left or right, or an empty list if
    /// `element` has none.
    pub fn get_movable_sub_elements(&self, db: &RoverDb, element: &SyntaxNode) -> Vec<SyntaxNode> {
        todo!()
    }
}
