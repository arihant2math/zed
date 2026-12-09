//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/ty/FnSig.kt

use rover_db::RoverDb;

use crate::types::ty::ty::{FnSig, RsCallable};

impl FnSig {
    /// The signature of `callable`: the `self` parameter type (if any) followed by the value
    /// parameter types, and the return type, wrapped into a `Future` for `async` functions.
    pub fn of(db: &RoverDb, callable: &RsCallable) -> FnSig {
        todo!()
    }
}
