//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve/ref/RsMacroBodyReferenceDelegateImpl.kt

use rover_base::openapiext::Testmark;
use rover_base::text::TextRange;
use rover_db::RoverDb;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::psi::element::{AnyRsElement, FromPsiNode, PsiNode, RsNode};
use crate::resolve::ref_::rs_reference::RsReference;
use crate::resolve::ref_::rs_reference_base::RsReferenceBase;

/// A reference of an identifier in a macro body (`RsMacroBodyIdent` or
/// `RsMacroBodyQuoteIdent`) that delegates to the references of the elements the identifier
/// is expanded to.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsMacroBodyReferenceDelegateImpl {
    base: RsReferenceBase<RsNode>,
}

impl RsMacroBodyReferenceDelegateImpl {
    pub fn new(element: PsiNode<RsNode>) -> RsMacroBodyReferenceDelegateImpl {
        RsMacroBodyReferenceDelegateImpl {
            base: RsReferenceBase::new(element),
        }
    }

    pub fn element(&self) -> &PsiNode<RsNode> {
        &self.base.element
    }

    /// For each expansion of the identifier, the reference of its nearest ancestor (or itself)
    /// that has one.
    pub fn delegates(&self, db: &RoverDb) -> Vec<Box<dyn RsReference>> {
        todo!()
    }
}

impl RsReference for RsMacroBodyReferenceDelegateImpl {
    fn element(&self) -> AnyRsElement {
        AnyRsElement::from_psi_node(self.base.element.clone())
            .expect("invariant: macro body identifiers are Rust elements")
    }

    fn multi_resolve(&self, db: &RoverDb) -> Vec<AnyRsElement> {
        let mut resolved = Vec::new();
        for delegate in self.delegates(db) {
            for element in delegate.multi_resolve(db) {
                if !resolved.contains(&element) {
                    resolved.push(element);
                }
            }
        }
        resolved
    }

    fn range_in_element(&self, db: &RoverDb) -> TextRange {
        self.base.range_in_element(db)
    }

    fn is_reference_to(&self, db: &RoverDb, element: &AnyRsElement) -> bool {
        self.delegates(db)
            .iter()
            .any(|delegate| delegate.is_reference_to(db, element))
    }

    fn handle_element_rename(&self, db: &RoverDb, editor: &mut SyntaxEditor, new_name: &str) {
        self.base.handle_element_rename(db, editor, new_name)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct RsMacroBodyReferenceDelegateImplTestmarks;

impl RsMacroBodyReferenceDelegateImplTestmarks {
    pub const TOUCHED: Testmark = Testmark::new("Touched");
}
