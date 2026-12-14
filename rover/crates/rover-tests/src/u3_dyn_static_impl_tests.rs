//! Regression tests for supertrait obligations of trait impls for trait objects with a region
//! bound (`impl Value for dyn Error + 'static` with a sealing supertrait implemented for the same
//! type).

use std::sync::Arc;

use rover_base::openapiext::set_unit_test_mode;
use rover_test_harness::descriptors::ProjectDescriptor;
use rover_test_harness::harness::RsAnnotatorTestBase;

use crate::engine::RoverEngine;

fn error_annotator(descriptor: ProjectDescriptor) -> RsAnnotatorTestBase {
    set_unit_test_mode(true);
    RsAnnotatorTestBase::with_annotators(&["RsErrorAnnotator"])
        .hooks(Arc::new(RoverEngine::new()))
        .descriptor(descriptor)
}

#[test]
fn sealed_supertrait_of_impl_for_dyn_error_static() {
    error_annotator(ProjectDescriptor::WithStdlib).check_by_text(
        r#"
        use std::error::Error;
        mod sealed { pub trait Sealed {} }
        pub trait Value: sealed::Sealed { fn describe(&self) -> String; }
        impl sealed::Sealed for dyn Error + 'static {}
        impl Value for dyn Error + 'static {
            fn describe(&self) -> String { self.to_string() }
        }
        impl sealed::Sealed for dyn Error + Send + 'static {}
        impl Value for dyn Error + Send + 'static {
            fn describe(&self) -> String { self.to_string() }
        }
        impl sealed::Sealed for dyn Error + Sync + 'static {}
        impl Value for dyn Error + Sync + 'static {
            fn describe(&self) -> String { self.to_string() }
        }
        impl sealed::Sealed for dyn Error + Send + Sync + 'static {}
        impl Value for dyn Error + Send + Sync + 'static {
            fn describe(&self) -> String { self.to_string() }
        }
        pub fn describe(error: &(dyn Error + 'static)) -> String { error.describe() }
    "#,
    );
}

#[test]
fn supertrait_of_impl_for_dyn_trait_with_region_bound() {
    error_annotator(ProjectDescriptor::WithStdlib).check_by_text(
        r#"
        trait Base {}
        trait Sealed {}
        trait Value: Sealed {}
        impl Sealed for dyn Base + 'static {}
        impl Value for dyn Base + 'static {}
        impl Sealed for dyn Base + Send + 'static {}
        impl Value for dyn Base + Send + 'static {}
    "#,
    );
}

#[test]
fn supertrait_of_impl_for_dyn_trait_is_missing() {
    error_annotator(ProjectDescriptor::WithStdlib).check_by_text(
        r#"
        trait Base {}
        mod sealed { pub trait Sealed {} }
        trait Value: sealed::Sealed {}
        impl sealed::Sealed for dyn Base + Send + 'static {}
        impl <error descr="the trait bound `dyn Base: sealed::Sealed` is not satisfied [E0277]">Value</error> for dyn Base + 'static {}
    "#,
    );
}

