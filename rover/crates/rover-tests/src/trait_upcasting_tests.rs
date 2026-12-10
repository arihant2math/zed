//! Regression tests for trait object upcasting coercions (`trait_upcasting`, Rust 1.86).

use std::sync::Arc;

use rover_base::openapiext::set_unit_test_mode;
use rover_test_harness::descriptors::ProjectDescriptor;
use rover_test_harness::harness::RsInspectionsTestBase;

use crate::engine::RoverEngine;

fn type_check() -> RsInspectionsTestBase {
    set_unit_test_mode(true);
    RsInspectionsTestBase::with_inspection("RsTypeCheckInspection")
        .hooks(Arc::new(RoverEngine::new()))
        .descriptor(ProjectDescriptor::WithStdlib)
}

#[test]
fn upcast_references() {
    type_check().check_by_text(
        r#"
        trait Base { fn id(&self) -> u32; }
        trait Sub: Base { fn extra(&self); }
        fn take_base(b: &dyn Base) -> u32 { b.id() }
        fn take_base_mut(b: &mut dyn Base) -> u32 { b.id() }
        fn call(s: &dyn Sub, m: &mut dyn Sub) {
            take_base(s);
            take_base(m);
            take_base_mut(m);
            let _: &dyn Base = s;
        }
    "#,
    );
}

#[test]
fn upcast_raw_pointers() {
    type_check().check_by_text(
        r#"
        trait Base {}
        trait Sub: Base {}
        fn call(c: *const dyn Sub, m: *mut dyn Sub, r: &mut dyn Sub) {
            let _: *const dyn Base = c;
            let _: *mut dyn Base = m;
            let _: *const dyn Base = m;
            let _: *mut dyn Base = r;
        }
    "#,
    );
}

#[test]
fn upcast_smart_pointers() {
    type_check().check_by_text(
        r#"
        use std::rc::Rc;
        use std::sync::Arc;
        trait Base { fn id(&self) -> u32; }
        trait Sub: Base { fn extra(&self); }
        fn take_arc(b: Arc<dyn Base>) {}
        fn call(boxed: Box<dyn Sub>, arc: Arc<dyn Sub>, rc: Rc<dyn Sub>) -> Box<dyn Base> {
            take_arc(arc);
            let _: Rc<dyn Base> = rc;
            boxed
        }
    "#,
    );
}

#[test]
fn upcast_multi_level_chain() {
    type_check().check_by_text(
        r#"
        trait Base {}
        trait Sub1: Base {}
        trait Other {}
        trait Sub2: Other + Sub1 {}
        fn call(r: &dyn Sub2, b: Box<dyn Sub2>) -> Box<dyn Base> {
            let _: &dyn Sub1 = r;
            let _: &dyn Base = r;
            let _: &dyn Other = r;
            b
        }
    "#,
    );
}

#[test]
fn upcast_with_where_clause_supertrait() {
    type_check().check_by_text(
        r#"
        trait Base {}
        trait Sub where Self: Base {}
        fn call(r: &dyn Sub) {
            let _: &dyn Base = r;
        }
    "#,
    );
}

#[test]
fn upcast_generic_supertrait() {
    type_check().check_by_text(
        r#"
        trait Base<T> {}
        trait Sub<T>: Base<T> {}
        trait Concrete: Base<u8> {}
        fn call<T>(r: &dyn Sub<T>, c: &dyn Concrete) {
            let _: &dyn Base<T> = r;
            let _: &dyn Base<u8> = c;
            let _: &dyn Base<u16> = <error>c</error>;
        }
    "#,
    );
}

#[test]
fn upcast_associated_types() {
    type_check().check_by_text(
        r#"
        trait Base { type Item; }
        trait Sub: Base {}
        fn call(r: &dyn Sub<Item = u8>) {
            let _: &dyn Base<Item = u8> = r;
            let _: &dyn Base<Item = u16> = <error>r</error>;
        }
    "#,
    );
}

#[test]
fn upcast_auto_traits() {
    type_check().check_by_text(
        r#"
        trait Base {}
        trait Sub: Base {}
        trait SendSub: Base + Send {}
        fn call(r: &(dyn Sub + Send), s: &dyn SendSub, b: &dyn Sub) {
            let _: &(dyn Base + Send) = r;
            let _: &dyn Base = r;
            let _: &dyn Send = r;
            let _: &(dyn Base + Send) = s;
            let _: &(dyn Base + Send) = <error>b</error>;
        }
    "#,
    );
}

#[test]
fn unrelated_trait_object_is_mismatch() {
    type_check().check_by_text(
        r#"
        trait Base {}
        trait Sub: Base {}
        trait Other {}
        fn take_other(o: &dyn Other) {}
        fn call(r: &dyn Sub, m: &mut dyn Sub, b: Box<dyn Sub>) -> Box<dyn Other> {
            take_other(<error>r</error>);
            let _: &mut dyn Other = <error>m</error>;
            <error>b</error>
        }
    "#,
    );
}

#[test]
fn downcast_is_mismatch() {
    type_check().check_by_text(
        r#"
        trait Base {}
        trait Sub: Base {}
        fn call(r: &dyn Base, b: std::sync::Arc<dyn Base>) {
            let _: &dyn Sub = <error>r</error>;
            let _: std::sync::Arc<dyn Sub> = <error>b</error>;
        }
    "#,
    );
}

#[test]
fn mutability_still_checked() {
    type_check().check_by_text(
        r#"
        trait Base {}
        trait Sub: Base {}
        fn call(r: &dyn Sub) {
            let _: &mut dyn Base = <error>r</error>;
        }
    "#,
    );
}

#[test]
fn unsize_raw_pointers() {
    type_check().check_by_text(
        r#"
        trait Base {}
        struct S;
        impl Base for S {}
        fn call(c: *const [u8; 3], m: *mut [u8; 3], s: *mut S, r: &mut [u8; 3]) {
            let _: *const [u8] = c;
            let _: *mut [u8] = m;
            let _: *const [u8] = m;
            let _: *const dyn Base = s;
            let _: *mut [u8] = r;
            let _: *mut [u8] = <error>c</error>;
        }
    "#,
    );
}

#[test]
fn upcast_std_supertraits() {
    type_check().check_by_text(
        r#"
        use std::error::Error;
        use std::fmt::{Debug, Display};
        fn call(f: &dyn Fn(i32) -> i32, e: Box<dyn Error + Send + Sync>, d: &dyn Error) {
            let _: &dyn FnMut(i32) -> i32 = f;
            let _: &dyn FnOnce(i32) -> i32 = f;
            let _: &dyn Display = d;
            let _: &dyn Debug = d;
            let _: Box<dyn Error> = e;
            let _: &dyn FnMut(u8) -> i32 = <error>f</error>;
        }
    "#,
    );
}
