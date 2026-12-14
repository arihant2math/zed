//! Regression tests for parameters, call arguments and struct literal fields disabled by their own
//! `#[cfg]` attributes: they must not be counted, matched with each other or reported as
//! duplicates.

use std::sync::Arc;

use rover_base::openapiext::set_unit_test_mode;
use rover_test_harness::descriptors::ProjectDescriptor;
use rover_test_harness::harness::{
    RsAnnotatorTestBase, RsInspectionsTestBase, RsTypificationTestBase,
};

use crate::engine::RoverEngine;

fn engine() -> Arc<RoverEngine> {
    set_unit_test_mode(true);
    Arc::new(RoverEngine::new())
}

fn annotator(name: &str) -> RsAnnotatorTestBase {
    RsAnnotatorTestBase::with_annotators(&[name])
        .hooks(engine())
        .descriptor(ProjectDescriptor::WithStdlib)
        .cfg_options(&["intellij_rust"])
}

fn error_annotator() -> RsAnnotatorTestBase {
    annotator("RsErrorAnnotator")
}

fn expression_annotator() -> RsAnnotatorTestBase {
    annotator("RsExpressionAnnotator")
}

fn type_check() -> RsInspectionsTestBase {
    RsInspectionsTestBase::with_inspection("RsTypeCheckInspection")
        .hooks(engine())
        .descriptor(ProjectDescriptor::WithStdlib)
        .cfg_options(&["intellij_rust"])
}

fn typification() -> RsTypificationTestBase {
    RsTypificationTestBase::new()
        .hooks(engine())
        .descriptor(ProjectDescriptor::WithStdlib)
        .cfg_options(&["intellij_rust"])
}

#[test]
fn method_parameter_disabled_by_cfg_is_not_counted() {
    error_annotator().check_by_text(
        r#"
        struct Handle(u32);
        impl Handle {
            fn register(&self, #[cfg(not(intellij_rust))] name: &str) -> u32 { self.0 }
            fn pair(&self, a: u32, #[cfg(not(intellij_rust))] b: u32, c: u32) {}
        }
        fn main(h: Handle) {
            h.register();
            h.pair(1, 2);
            h.register(<error descr="This function takes 0 parameters but 1 parameter was supplied [E0061]">"x"</error>);
            h.pair(1<error descr="This function takes 2 parameters but 1 parameter was supplied [E0061]">)</error>;
        }
    "#,
    );
}

#[test]
fn argument_disabled_by_cfg_is_not_counted() {
    error_annotator().check_by_text(
        r#"
        fn one(a: u32) {}
        struct S;
        impl S { fn one(&self, a: u32) {} }
        fn main(s: S) {
            one(#[cfg(not(intellij_rust))] 1, 2);
            one(1, #[cfg(not(intellij_rust))] 2);
            s.one(#[cfg(not(intellij_rust))] 1, 2);
            one(#[cfg(intellij_rust)] 1, <error descr="This function takes 1 parameter but 2 parameters were supplied [E0061]">2</error>);
            one(#[cfg(not(intellij_rust))] 1<error descr="This function takes 1 parameter but 0 parameters were supplied [E0061]">)</error>;
        }
    "#,
    );
}

#[test]
fn attributes_of_the_leading_operand_disable_the_whole_argument() {
    error_annotator().check_by_text(
        r#"
        fn one(a: u32) {}
        struct S { f: u32 }
        impl S {
            fn one(&self, a: u32) {}
            fn two(&self) {
                one(self.f, #[cfg(not(intellij_rust))] self.f);
                self.one(#[cfg(not(intellij_rust))] self.f.clone(), 1);
                one(#[cfg(not(intellij_rust))] self.f + 1, 2);
            }
        }
    "#,
    );
}

#[test]
fn arguments_under_unknown_cfg_are_not_counted_against_the_function() {
    error_annotator().check_by_text(
        r#"
        fn one(a: u32) {}
        fn two(a: u32, b: u32) {}
        fn main() {
            one(
                #[cfg(test)] 1,
                #[cfg(not(test))] 2,
            );
            two(0, #[cfg(test)] 1);
            two(0, #[cfg(test)] 1, #[cfg(not(test))] 2);
            one(#[cfg(test)] 1, 2, <error descr="This function takes 1 parameter but 2 parameters were supplied [E0061]">3</error>);
        }
    "#,
    );
}

#[test]
fn disabled_argument_and_parameter_do_not_shift_types() {
    type_check().check_by_text(
        r#"
        struct Loop;
        struct Handle(u32);
        impl Handle {
            fn dispatch(
                &mut self,
                #[cfg(not(intellij_rust))] native_loop: &Loop,
                buffer: &mut String,
                queue: &mut Vec<u32>,
                event: u32,
            ) {}
        }
        fn dispatch(#[cfg(not(intellij_rust))] native_loop: &Loop, buffer: &mut String, event: u32) {}
        fn run(handle: &mut Handle, buffer: &mut String, queue: &mut Vec<u32>) {
            handle.dispatch(
                #[cfg(not(intellij_rust))]
                &Loop,
                buffer,
                queue,
                7,
            );
            dispatch(#[cfg(not(intellij_rust))] &Loop, buffer, 7);
        }
    "#,
    );
}

#[test]
fn disabled_argument_is_not_matched_with_a_parameter() {
    typification().test_expr(
        r#"
        fn foo(a: u8) {}
        fn main() {
            let a = 0;
            let b = 0;
            foo(#[cfg(not(intellij_rust))] a, b);
            b;
        } //^ u8
    "#,
    );
}

#[test]
fn struct_literal_fields_under_exclusive_cfgs_are_not_duplicates() {
    expression_annotator().check_by_text(
        r#"
        struct Aligned { align: [u32; 0], bytes: [u8; 4] }
        static A: Aligned = Aligned {
            align: [],
            #[cfg(not(intellij_rust))]
            bytes: [1, 2, 3, 4],
            #[cfg(intellij_rust)]
            bytes: [4, 3, 2, 1],
        };
        static B: Aligned = Aligned {
            align: [],
            #[cfg(test)]
            bytes: [1, 2, 3, 4],
            #[cfg(not(test))]
            bytes: [4, 3, 2, 1],
        };
        static C: Aligned = Aligned {
            align: [],
            bytes: [1, 2, 3, 4],
            <error descr="Duplicate field">bytes</error>: [4, 3, 2, 1],
        };
    "#,
    );
}

#[test]
fn struct_literal_field_disabled_by_cfg_does_not_initialize_the_field() {
    expression_annotator().check_by_text(
        r#"
        struct S { a: u32, #[cfg(not(intellij_rust))] b: u32 }
        fn main() {
            let _ = S { a: 1, #[cfg(not(intellij_rust))] b: 2 };
            let _ = <error descr="Some fields are missing">S</error> { #[cfg(not(intellij_rust))] a: 1 };
        }
    "#,
    );
}

#[test]
fn struct_literal_field_disabled_by_cfg_is_not_type_checked() {
    type_check().check_by_text(
        r#"
        struct S {
            #[cfg(intellij_rust)] a: u32,
            #[cfg(not(intellij_rust))] a: &'static str,
        }
        fn main() {
            let _ = S {
                #[cfg(intellij_rust)] a: 1,
                #[cfg(not(intellij_rust))] a: "one",
            };
        }
    "#,
    );
}

#[test]
fn arguments_under_exclusive_unknown_cfgs_are_typified() {
    typification().test_expr(
        r#"
        fn locale(o: Option<String>) {
            let r = o.or_else(
                #[cfg(not(test))]
                {
                    || Some("en".to_owned())
                },
                #[cfg(test)]
                {
                    || Some("en_US".to_owned())
                },
            );
            r;
        } //^ Option<String>
    "#,
    );
}

#[test]
fn disabled_struct_literal_field_is_typified_but_not_matched() {
    typification().test_expr(
        r#"
        struct S { a: u8 }
        fn main() {
            let x = 0;
            let s = S { #[cfg(not(intellij_rust))] a: 1u16, a: x };
            x;
        } //^ u8
    "#,
    );
}
