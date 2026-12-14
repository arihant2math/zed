//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/ty/TyTraitObject.kt

use rover_db::RoverDb;
use rustc_hash::FxHashSet;
use rover_syntax::generated::nodes::RsTraitItem;

use crate::psi::completion_utils::original_or_self;
use crate::psi::element::PsiNode;
use crate::psi::ext::{RsGenericDeclarationExt, RsTraitItemBoundElementExt, RsTraitItemExt};
use crate::types::bound_element::BoundElement;
use crate::types::regions::Region;
use crate::types::ty::ty::{Ty, TyTraitObject};

impl TyTraitObject {
    /// `dyn Trait` with the trait's own generic parameters as arguments.
    pub fn value_of(db: &RoverDb, trait_: &PsiNode<RsTraitItem>) -> TyTraitObject {
        let item = original_or_self(db, trait_);
        TyTraitObject::new(vec![item.with_default_subst(db)], Region::ReUnknown, false)
    }

    /// The values of the generic parameters of all the traits, in declaration order.
    pub fn type_arguments(&self, db: &RoverDb) -> Vec<Ty> {
        let subst = self.type_parameter_values();
        self.traits
            .iter()
            .flat_map(|it| it.element.type_parameters(db))
            .map(|it| {
                subst
                    .get_rs_type_parameter(db, &it)
                    .cloned()
                    .unwrap_or_else(Ty::unknown)
            })
            .collect()
    }

    pub fn get_trait_bounds_transitively(
        &self,
        db: &RoverDb,
    ) -> Vec<BoundElement<PsiNode<RsTraitItem>>> {
        self.traits
            .iter()
            .flat_map(|it| it.get_flatten_hierarchy(db, Some(&Ty::unknown())))
            .collect()
    }

    /// The single trait of the object, or its single non-auto trait, e.g. `Foo` for
    /// `dyn Foo + Send`.
    pub fn base_trait(&self, db: &RoverDb) -> Option<PsiNode<RsTraitItem>> {
        if let [single] = self.traits.as_slice() {
            return Some(single.element.clone());
        }
        let mut non_auto = self.traits.iter().filter(|it| !it.element.is_auto(db));
        match (non_auto.next(), non_auto.next()) {
            (Some(it), None) => Some(it.element.clone()),
            _ => None,
        }
    }

    /// The first non-auto trait of the object, or its first trait if all of them are auto
    /// traits, e.g. `Fn()` for both `dyn Fn() + Send` and `dyn Send + Fn()`.
    pub fn principal_trait(&self, db: &RoverDb) -> Option<&BoundElement<PsiNode<RsTraitItem>>> {
        self.traits
            .iter()
            .find(|it| !it.element.is_auto(db))
            .or_else(|| self.traits.first())
    }

    pub fn has_non_auto_trait(&self, db: &RoverDb) -> bool {
        self.traits.iter().any(|it| !it.element.is_auto(db))
    }

    /// Whether both objects have the same auto traits, including those implied by supertraits:
    /// `dyn Error + Send + Sync` and `dyn Error + Sync + Send` do, `dyn Error + Send` and
    /// `dyn Error` don't. Objects with an unresolved bound match any auto traits.
    pub fn has_same_auto_traits(&self, db: &RoverDb, other: &TyTraitObject) -> bool {
        if self.has_unresolved_bound || other.has_unresolved_bound {
            return true;
        }
        let explicit = |object: &TyTraitObject| {
            object
                .traits
                .iter()
                .filter(|it| it.element.is_auto(db))
                .map(|it| it.element.clone())
                .collect::<FxHashSet<_>>()
        };
        if explicit(self) == explicit(other) {
            return true;
        }
        let transitive = |object: &TyTraitObject| {
            object
                .get_trait_bounds_transitively(db)
                .into_iter()
                .filter(|it| it.element.is_auto(db))
                .map(|it| it.element)
                .collect::<FxHashSet<_>>()
        };
        transitive(self) == transitive(other)
    }
}
