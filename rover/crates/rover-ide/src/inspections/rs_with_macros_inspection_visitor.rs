//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsWithMacrosInspectionVisitor.kt

use rover_core::psi::element::{FromPsiNode, PsiNode, RsNode};
use rover_core::psi::ext::AnyRsAttrProcMacroOwner;
use rover_db::RoverDb;
use rover_syntax::red::SyntaxElement;

/// A non-recursive element visitor that, when it faces an item with an attribute procedural
/// macro, also visits all elements expanded from the macro. Intended to be used in
/// [`RsLocalInspectionTool`](crate::inspections::RsLocalInspectionTool) implementations.
pub trait RsWithMacrosInspectionVisitor {
    /// Visits one element, of the file or of a macro expansion.
    fn visit_element(&mut self, db: &RoverDb, element: &SyntaxElement);

    /// Visits `element` and, if it is an item with an attribute procedural macro, the elements
    /// expanded from the macro.
    fn visit(&mut self, db: &RoverDb, element: &SyntaxElement) {
        self.visit_element(db, element);
        if let Some(item) = element.as_node().and_then(|node| {
            AnyRsAttrProcMacroOwner::from_psi_node(PsiNode::new(RsNode::from(node.clone())))
        }) {
            visit_macro_expansion(self, db, &item);
        }
    }
}

/// Visits the elements expanded from the attribute macro of `item`, and from the attribute
/// macros of the items of the expansion.
fn visit_macro_expansion<V: RsWithMacrosInspectionVisitor + ?Sized>(
    visitor: &mut V,
    db: &RoverDb,
    item: &AnyRsAttrProcMacroOwner,
) {
    todo!()
}
