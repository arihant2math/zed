//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/ty/TyAdt.kt

use rover_db::RoverDb;

use crate::types::substitution::Substitution;
use crate::types::ty::ty::{AnyRsStructOrEnumItemElement, TyAdt};

impl TyAdt {
    /// The ADT declared by `struct_` with its own generic parameters as arguments, e.g.
    /// `S<T>` for `struct S<T>`.
    pub fn value_of(db: &RoverDb, struct_: &AnyRsStructOrEnumItemElement) -> TyAdt {
        todo!()
    }

    /// Bindings of the item's generic parameters to the type, region and const arguments.
    /// Missing arguments are bound to unknown values.
    pub fn type_parameter_values(&self, db: &RoverDb) -> Substitution {
        todo!()
    }
}
