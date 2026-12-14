//! A sealed supertrait implemented for `dyn Error + 'static` trait objects (as tracing-core does).
//! Rover: E0277 "the trait bound `dyn Error: ::Sealed` is not satisfied" on both `impl Value for dyn ..`
//! (the impl of the supertrait for the same `dyn` type is not matched; the path is also printed as
//! `::Sealed`).

use std::error::Error;

mod sealed {
    pub trait Sealed {}
}

pub trait Value: sealed::Sealed {
    fn describe(&self) -> String;
}

impl sealed::Sealed for dyn Error + 'static {}

impl Value for dyn Error + 'static {
    fn describe(&self) -> String {
        self.to_string()
    }
}

impl sealed::Sealed for dyn Error + Send + Sync + 'static {}

impl Value for dyn Error + Send + Sync + 'static {
    fn describe(&self) -> String {
        self.to_string()
    }
}

pub fn describe(error: &(dyn Error + 'static)) -> String {
    error.describe()
}
