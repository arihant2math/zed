//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve/ref/RsPathReference.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsPath;

use crate::psi::element::{AnyRsElement, PsiNode};
use crate::resolve::RsPathResolveResult;
use crate::resolve::ref_::rs_reference::RsReference;
use crate::resolve::scope_entry::Namespaces;
use crate::types::bound_element::BoundElement;
use crate::types::substitution::Substitution;

/// A reference of an `RsPath`.
pub trait RsPathReference: RsReference {
    /// The referencing path.
    fn path(&self) -> PsiNode<RsPath>;

    fn resolve_if_visible(&self, db: &RoverDb) -> Option<AnyRsElement> {
        let mut resolved = self.multi_resolve_if_visible(db);
        if resolved.len() == 1 {
            resolved.pop()
        } else {
            None
        }
    }

    fn multi_resolve_if_visible(&self, db: &RoverDb) -> Vec<AnyRsElement> {
        self.multi_resolve(db)
    }

    fn raw_multi_resolve(&self, db: &RoverDb) -> Vec<RsPathResolveResult<AnyRsElement>> {
        self.multi_resolve(db)
            .into_iter()
            .map(|element| RsPathResolveResult {
                element,
                resolved_subst: Substitution::empty(),
                is_visible: true,
                namespaces: Namespaces::empty(),
            })
            .collect()
    }

    /// The resolved element together with the generic arguments of the path.
    fn advanced_resolve(&self, db: &RoverDb) -> Option<BoundElement<AnyRsElement>> {
        self.resolve(db).map(BoundElement::new)
    }
}
