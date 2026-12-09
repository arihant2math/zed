//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/ty/FnSig.kt

use rover_db::RoverDb;

use crate::types::infer::{
    TypeInferenceWalkerKnownItemsExt, TypeInferenceWalkerRsSelfParameterExt,
};
use crate::types::ty::ty::{FnSig, RsCallable, Unsafety};

impl FnSig {
    /// The signature of `callable`: the `self` parameter type (if any) followed by the value
    /// parameter types, and the return type, wrapped into a `Future` for `async` functions.
    pub fn of(db: &RoverDb, callable: &RsCallable) -> FnSig {
        let mut param_types = Vec::new();
        if let Some(self_parameter) = callable.self_parameter(db) {
            param_types.push(self_parameter.type_of_value(db));
        }
        param_types.extend(callable.parameter_types(db));

        let raw_return_type = callable.raw_return_type(db);
        let ret_type = if callable.is_async(db) {
            callable.known_items(db).make_future(db, raw_return_type)
        } else {
            raw_return_type
        };
        FnSig::new(
            param_types,
            ret_type,
            Unsafety::from_boolean(callable.is_actually_unsafe(db)),
        )
    }
}
