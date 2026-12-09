//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/ssr/RsCompilingVisitor.kt

use rover_core::psi::rs_recursive_visitor::RsRecursiveVisitor;
use rover_syntax::red::{SyntaxElement, SyntaxNode};

use crate::ssr::{CompiledPattern, MatchingHandler};

/// The platform side of compiling a search pattern: it assigns a matching handler to every
/// element of the pattern tree.
pub trait GlobalCompilingVisitor {
    /// The pattern being compiled.
    fn pattern(&mut self) -> &mut dyn CompiledPattern;

    /// Creates and registers the matching handler of `element`, which is a substitution handler
    /// for typed variables and a plain one otherwise.
    fn handle(&mut self, element: &SyntaxElement);
}

// TODO: implement WordOptimizer and filters
pub struct RsCompilingVisitor<'a> {
    compiling_visitor: &'a mut dyn GlobalCompilingVisitor,
}

impl<'a> RsCompilingVisitor<'a> {
    pub fn new(compiling_visitor: &'a mut dyn GlobalCompilingVisitor) -> RsCompilingVisitor<'a> {
        RsCompilingVisitor { compiling_visitor }
    }

    pub fn compile(&mut self, top_level_elements: Option<&[SyntaxNode]>) {
        let Some(top_level_elements) = top_level_elements else {
            return;
        };

        for node in top_level_elements {
            let element = SyntaxElement::Node(node.clone());
            self.visit_element(&element);
            let pattern = self.compiling_visitor.pattern();
            let handler = pattern.handler(&element);
            pattern.set_handler(&element, MatchingHandler::TopLevel(Box::new(handler)));
        }
    }
}

impl RsRecursiveVisitor for RsCompilingVisitor<'_> {
    fn visit_element(&mut self, element: &SyntaxElement) {
        self.compiling_visitor.handle(element);
        self.visit_children(element);
    }
}
