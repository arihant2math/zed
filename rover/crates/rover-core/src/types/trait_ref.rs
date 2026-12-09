//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/TraitRef.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsTraitItem;

use crate::psi::element::PsiNode;
use crate::psi::ext::*;
use crate::types::bound_element::BoundElement;
use crate::types::ty::ty::{Ty, TypeFoldable, TypeFolder, TypeVisitable, TypeVisitor};

/// A complete reference to a trait. These take numerous guises in syntax, but perhaps the most
/// recognizable form is in a where clause: `T : Foo<U>`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TraitRef {
    pub self_ty: Ty,
    pub trait_: BoundElement<PsiNode<RsTraitItem>>,
}

impl TraitRef {
    pub fn new(self_ty: Ty, trait_: BoundElement<PsiNode<RsTraitItem>>) -> TraitRef {
        TraitRef { self_ty, trait_ }
    }

    /// This trait reference together with the references to all the supertraits of the trait,
    /// transitively, for the same self type.
    pub fn flatten_hierarchy(&self, db: &RoverDb) -> Vec<TraitRef> {
        self.trait_
            .get_flatten_hierarchy(db, Some(&self.self_ty))
            .into_iter()
            .map(|it| TraitRef::new(self.self_ty.clone(), it))
            .collect()
    }

    /// `SelfTy: Trait<A, B>`, with unbound type arguments rendered as unknown types.
    pub fn render(&self, db: &RoverDb) -> String {
        todo!()
    }
}

impl TypeVisitable for TraitRef {
    fn super_visit_with<V: TypeVisitor>(&self, visitor: &mut V) -> bool {
        self.self_ty.visit_with(visitor) || self.trait_.visit_with(visitor)
    }
}

impl TypeFoldable for TraitRef {
    fn super_fold_with<F: TypeFolder>(&self, folder: &mut F) -> TraitRef {
        TraitRef {
            self_ty: self.self_ty.fold_with(folder),
            trait_: self.trait_.fold_with(folder),
        }
    }
}
