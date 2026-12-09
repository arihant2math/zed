//! Regression tests for items with attributes of the compiler's predefined tools
//! (`#[diagnostic::on_unimplemented]`, `#[diagnostic::do_not_recommend]`, ...).

use std::sync::Arc;

use rover_base::openapiext::set_unit_test_mode;
use rover_test_harness::descriptors::ProjectDescriptor;
use rover_test_harness::harness::{RsInspectionsTestBase, RsResolveTestBase};

use crate::engine::RoverEngine;

fn engine() -> Arc<RoverEngine> {
    set_unit_test_mode(true);
    Arc::new(RoverEngine::new())
}

fn resolve() -> RsResolveTestBase {
    RsResolveTestBase::new()
        .hooks(engine())
        .descriptor(ProjectDescriptor::Default)
}

#[test]
fn trait_with_diagnostic_on_unimplemented() {
    resolve().check_by_code(
        r#"
        #[diagnostic::on_unimplemented(message = "`{Self}` cannot be visited")]
        pub trait Visit { fn visit(&self) -> u8; }
                //X
        pub fn f<V: Visit>(v: V) -> u8 { v.visit() }
                  //^
    "#,
    );
}

#[test]
fn trait_with_diagnostic_on_unimplemented_in_cfg_attr() {
    resolve().check_by_code(
        r#"
        #[cfg_attr(not(no_such_cfg), diagnostic::on_unimplemented(message = "no"))]
        pub trait Expected { fn expected(&self) -> u8; }
                //X
        pub fn f<V: Expected>(v: V) -> u8 { v.expected() }
                  //^
    "#,
    );
}

#[test]
fn method_of_trait_with_diagnostic_attribute() {
    resolve().check_by_code(
        r#"
        #[diagnostic::on_unimplemented(message = "no")]
        pub trait Visit { fn visit(&self) -> u8; }
                           //X
        pub fn f<V: Visit>(v: V) -> u8 { v.visit() }
                                         //^
    "#,
    );
}

#[test]
fn impl_with_diagnostic_do_not_recommend() {
    resolve().check_by_code(
        r#"
        pub trait Visit { fn visit(&self) -> u8; }
        struct S;
        #[diagnostic::do_not_recommend]
        impl Visit for S { fn visit(&self) -> u8 { 0 } }
                            //X
        fn f(s: S) -> u8 { s.visit() }
                           //^
    "#,
    );
}

#[test]
fn items_with_other_predefined_tool_attributes() {
    resolve().check_by_code(
        r#"
        #[miri::foo]
        pub struct A;
        #[rust_analyzer::skip]
        pub struct B;
                 //X
        fn f(_: A) -> B { B }
                        //^
    "#,
    );
}

#[test]
fn no_unresolved_reference_in_diagnostic_attribute() {
    RsInspectionsTestBase::with_inspection("RsUnresolvedReferenceInspection")
        .hooks(engine())
        .check_by_text(
            r#"
        #[diagnostic::on_unimplemented(message = "`{Self}` cannot be visited")]
        pub trait Visit { fn visit(&self) -> u8; }
        #[cfg_attr(not(no_such_cfg), diagnostic::on_unimplemented(message = "no"))]
        pub trait Expected { fn expected(&self) -> u8; }
        pub fn f<V: Visit + Expected>(v: V) -> u8 { v.visit() + v.expected() }
    "#,
        );
}
