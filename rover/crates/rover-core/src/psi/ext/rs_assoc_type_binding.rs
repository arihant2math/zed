//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsAssocTypeBinding.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsAssocTypeBinding, RsPath, RsTypeAlias};

use crate::psi::element::{PsiElement, PsiNode};
use crate::psi::ext::RsReferenceElement;
use crate::types::BoundElement;

pub trait RsAssocTypeBindingExt {
    /// The path the binding is an argument of. Bindings are allowed in method calls by the
    /// grammar, like `a.foo::<Item = i32>()`, so there may be none.
    fn parent_path(&self, db: &RoverDb) -> Option<PsiNode<RsPath>>;

    fn resolve_to_bound_assoc_type(
        &self,
        db: &RoverDb,
    ) -> Option<BoundElement<PsiNode<RsTypeAlias>>>;
}

impl RsAssocTypeBindingExt for PsiNode<RsAssocTypeBinding> {
    fn parent_path(&self, db: &RoverDb) -> Option<PsiNode<RsPath>> {
        self.ancestor_strict(db)
    }

    fn resolve_to_bound_assoc_type(
        &self,
        db: &RoverDb,
    ) -> Option<BoundElement<PsiNode<RsTypeAlias>>> {
        let path = self.path(db)?;
        let reference = RsReferenceElement::reference(&path, db)?;
        reference.advanced_resolve(db)?.downcast()
    }
}
