//! Regression tests for false-positive diagnostics found by the real-world QA runs on code that
//! `cargo check` accepts.

use std::sync::Arc;

use rover_base::openapiext::set_unit_test_mode;
use rover_test_harness::descriptors::ProjectDescriptor;
use rover_test_harness::harness::{
    HighlightFlags, RsAnnotatorTestBase, RsInspectionsTestBase, RsResolveTestBase,
    RsTypificationTestBase,
};

use crate::engine::RoverEngine;

fn inspection(name: &str) -> RsInspectionsTestBase {
    set_unit_test_mode(true);
    RsInspectionsTestBase::with_inspection(name)
        .hooks(Arc::new(RoverEngine::new()))
        .descriptor(ProjectDescriptor::WithStdlib)
}

fn typification() -> RsTypificationTestBase {
    set_unit_test_mode(true);
    RsTypificationTestBase::new()
        .hooks(Arc::new(RoverEngine::new()))
        .descriptor(ProjectDescriptor::WithStdlib)
}

fn check_format_errors(code: &str) {
    set_unit_test_mode(true);
    RsAnnotatorTestBase::with_annotators(&["RsFormatMacroAnnotator"])
        .hooks(Arc::new(RoverEngine::new()))
        .descriptor(ProjectDescriptor::WithStdlib)
        .check_by_text_with(
            code,
            HighlightFlags {
                ignore_extra_highlighting: true,
                ..HighlightFlags::ERRORS
            },
        );
}

#[test]
fn option_of_unsized_reference_is_copy() {
    inspection("RsBorrowCheckerInspection").check_by_text(
        r#"
        use std::path::Path;
        fn take(dir: Option<&Path>) -> usize { 0 }
        fn twice(dir: Option<&Path>, name: Option<&str>) -> usize {
            take(dir) + take(dir);
            let a = name;
            let b = name;
            0
        }
        fn more(p: &Path, o: Option<&u8>, q: Option<&[u8]>, t: (&str, u8)) {
            let a = p; let b = p;
            let a = o; let b = o;
            let a = q; let b = q;
            let a = t; let b = t;
        }
    "#,
    );
}

#[test]
fn destructuring_assignment_reinitializes_moved_place() {
    inspection("RsBorrowCheckerInspection").check_by_text(
        r#"
        fn split(mut rest: Vec<u8>, keys: &[u8]) -> usize {
            let mut total = 0;
            for k in keys {
                let evens;
                (evens, rest) = rest.into_iter().partition::<Vec<u8>, _>(|&a| a == *k);
                total += evens.len();
            }
            total
        }
        struct P { a: String, b: String }
        fn fields(p: P, mut a: String, mut b: String) -> usize {
            drop(a);
            drop(b);
            P { a, b } = p;
            a.len() + b.len()
        }
    "#,
    );
}

#[test]
fn option_of_unsized_reference_is_debug() {
    check_format_errors(
        r#"
        use std::path::Path;
        fn show(dir: Option<&Path>, bytes: &[u8]) -> String {
            format!("{:?} {:?}", dir, bytes)
        }
    "#,
    );
}

#[test]
fn clone_of_vec_and_box_behind_references() {
    inspection("RsTypeCheckInspection").check_by_text(
        r#"
        pub enum Error { Partial(Vec<Error>), WithDepth { depth: usize, err: Box<Error> }, Io }
        impl Clone for Error {
            fn clone(&self) -> Error {
                match *self {
                    Error::Partial(ref errs) => Error::Partial(errs.clone()),
                    Error::WithDepth { depth, ref err } => Error::WithDepth { depth, err: err.clone() },
                    Error::Io => Error::Io,
                }
            }
        }
        pub fn dup_vec(x: &Vec<u8>) -> Vec<u8> { x.clone() }
    "#,
    );
}

#[test]
fn borrow_of_key_by_itself_and_by_borrowed_form() {
    inspection("RsTypeCheckInspection").check_by_text(
        r#"
        use std::borrow::Borrow;
        #[derive(PartialEq, Eq)]
        pub struct Id(String);
        impl Borrow<str> for Id { fn borrow(&self) -> &str { &self.0 } }
        pub struct FlatMap<K, V> { keys: Vec<K>, values: Vec<V> }
        impl<K: PartialEq + Eq, V> FlatMap<K, V> {
            pub fn get<Q>(&self, key: &Q) -> Option<&V> where K: Borrow<Q>, Q: Eq + ?Sized {
                None
            }
        }
        fn get<K: Borrow<Q>, Q: ?Sized>(k: &K, key: &Q) -> u8 { 0 }
        pub fn by_id(map: &FlatMap<Id, u8>, id: &Id) -> Option<u8> { map.get(id).copied() }
        pub fn by_str(map: &FlatMap<Id, u8>, id: &str) -> Option<u8> { map.get(id).copied() }
        pub fn by_fn(k: &Id, id: &Id) -> u8 { get(k, id) + get(k, "a") }
    "#,
    );
}

#[test]
fn specialized_impl_is_preferred_over_blanket_impl() {
    inspection("RsTypeCheckInspection").check_by_text(
        r#"
        trait Name { fn name(&self) -> u8; }
        impl<T> Name for T { fn name(&self) -> u8 { 0 } }
        struct S;
        impl Name for S { fn name(&self) -> u8 { 1 } }
        fn f(s: S) -> u8 { s.name() }
    "#,
    );
}

#[test]
fn function_named_like_primitive_type() {
    inspection("RsWrongGenericArgumentsOrderInspection").check_by_text(
        r#"
        pub fn usize(v: &str) -> Result<usize, ()> { Ok(0) }
        pub fn u8() -> Option<u8> { None }
    "#,
    );
}

#[test]
fn function_named_like_primitive_type_is_not_its_type() {
    inspection("RsTypeCheckInspection").check_by_text(
        r#"
        pub fn usize(v: &str) -> Result<usize, ()> { Ok(v.len()) }
        pub fn twice(v: &str) -> usize { usize(v).unwrap() * 2 }
    "#,
    );
}

#[test]
fn match_over_enum_with_cfg_disabled_variants() {
    inspection("RsNonExhaustiveMatchInspection").check_by_text(
        r#"
        enum H {
            A(u8),
            #[cfg(unix)]
            B(u8),
            #[cfg(windows)]
            W,
        }
        fn f(h: &H) {
            match h {
                H::A(x) => {}
                #[cfg(unix)]
                H::B(_) => {}
            }
        }
        fn g(h: H) {
            match h {
                H::A(x) => {}
                H::B(_) => {}
                #[cfg(windows)]
                H::W => {}
            }
        }
        fn missing(h: H) {
            <error descr="Match must be exhaustive [E0004]">match</error> h {
                H::A(x) => {}
                #[cfg(windows)]
                H::B(_) => {}
            }
        }
    "#,
    );
}

#[test]
fn type_arguments_of_enum_variant_path() {
    typification().test_expr(
        r#"
        fn f() {
            let x = None::<String>;
            x;
          //^ Option<String>
        }
    "#,
    );
}

#[test]
fn type_arguments_of_qualified_enum_variant_path() {
    typification().test_expr(
        r#"
        fn f() {
            let x = Option::Some::<u8>(1);
            x;
          //^ Option<u8>
        }
    "#,
    );
}

#[test]
fn type_arguments_of_enum_path_before_variant() {
    typification().test_expr(
        r#"
        fn f() {
            let x = Option::<u16>::None;
            x;
          //^ Option<u16>
        }
    "#,
    );
}

#[test]
fn method_of_binding_from_turbofished_variant() {
    inspection("RsUnresolvedReferenceInspection").check_by_text(
        r#"
        mod ext {
            pub trait SinkExt { fn send(&mut self, item: ()) -> u8 { 0 } }
            impl<T> SinkExt for T {}
        }
        use std::sync::mpsc::Sender;
        fn f() {
            let x = None::<Sender<()>>;
            if let Some(r) = x {
                r.send(()).unwrap();
            }
        }
    "#,
    );
}

#[test]
fn associated_items_of_self_in_enum_definition() {
    inspection("RsUnresolvedReferenceInspection").check_by_text(
        r#"
        pub enum E {
            Struct { a: [(); Self::ASSOC], b: [(); Self::assoc()] },
            Tuple([(); Self::ASSOC]),
            Unknown([(); Self::<error descr="Unresolved reference: `MISSING`">MISSING</error>]),
        }
        impl E {
            const ASSOC: usize = 1;
            const fn assoc() -> usize { 0 }
        }
    "#,
    );
}

fn resolve() -> RsResolveTestBase {
    set_unit_test_mode(true);
    RsResolveTestBase::new()
        .hooks(Arc::new(RoverEngine::new()))
        .descriptor(ProjectDescriptor::Default)
}

#[test]
fn import_in_nested_local_mod() {
    resolve().check_by_code(
        r#"
        mod outer_items {
            pub struct S;
        }            //X
        fn main() {
            mod restricted {
                mod inner {
                    use crate::outer_items::S;
                    fn f() -> S { S }
                }           //^
            }
        }
    "#,
    );
}

#[test]
fn cfg_disabled_associated_type_of_impl() {
    inspection("RsTypeCheckInspection")
        .cfg_options(&["intellij_rust"])
        .check_by_text(
            r#"
        pub trait Tr {
            type Out;
            fn make(self) -> Self::Out;
        }
        pub struct A;
        pub struct B;
        pub struct S;
        impl Tr for S {
            #[cfg(not(intellij_rust))]
            type Out = A;
            #[cfg(intellij_rust)]
            type Out = B;
            fn make(self) -> Self::Out { B }
        }
        fn f() -> B { S.make() }
    "#,
        );
}
