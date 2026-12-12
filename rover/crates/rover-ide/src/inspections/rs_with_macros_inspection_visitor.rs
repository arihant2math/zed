//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsWithMacrosInspectionVisitor.kt

use rover_core::macros::macro_highlighting_util::{
    MacroCallPreparedForHighlighting, MacroHighlightingUtilExt,
};
use rover_core::psi::element::{FromPsiNode, PsiNode, RsNode};
use rover_core::psi::ext::{AnyRsAttrProcMacroOwner, AnyRsPossibleMacroCall, RsAttrProcMacroOwner};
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
    let Some(prepared) = prepare_attr(db, item, None) else {
        return;
    };
    let mut macros = vec![prepared];
    while let Some(prepared) = macros.pop() {
        for element in prepared.elements_for_error_highlighting(db) {
            visitor.visit_element(db, &element);
            let Some(owner) = element.as_node().and_then(|node| {
                AnyRsAttrProcMacroOwner::from_psi_node(PsiNode::new(RsNode::from(node.clone())))
            }) else {
                continue;
            };
            if let Some(nested) = prepare_attr(db, &owner, Some(&prepared)) {
                macros.push(nested);
            }
        }
    }
}

fn prepare_attr(
    db: &RoverDb,
    owner: &AnyRsAttrProcMacroOwner,
    ancestor_macro: Option<&MacroCallPreparedForHighlighting>,
) -> Option<MacroCallPreparedForHighlighting> {
    let attribute = owner.proc_macro_attribute(db)?;
    let attr = attribute.attr()?;
    AnyRsPossibleMacroCall::from(attr.clone())
        .prepare_for_expansion_highlighting(db, ancestor_macro)
}
