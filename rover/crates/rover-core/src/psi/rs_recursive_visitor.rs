//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/RsRecursiveVisitor.kt

use rover_base::cancel::check_canceled_current;
use rover_syntax::red::SyntaxElement;

/// A visitor that walks a whole syntax tree, tokens included.
///
/// Implementors override [`RsRecursiveVisitor::visit_element`] and call
/// [`RsRecursiveVisitor::visit_children`] to continue the walk into the children of an element.
pub trait RsRecursiveVisitor {
    fn visit_element(&mut self, element: &SyntaxElement) {
        self.visit_children(element);
    }

    fn visit_children(&mut self, element: &SyntaxElement) {
        check_canceled_current();
        if let SyntaxElement::Node(node) = element {
            for child in node.children_with_tokens() {
                self.visit_element(&child);
            }
        }
    }
}
