//! Regression tests for associated-type equalities that follow from declarations rather than
//! from the where clauses of the current item: bounds on associated types in their trait,
//! bindings on subtraits, `impl Trait` bindings and `Fn` sugar on supertraits.

use std::sync::Arc;

use rover_base::openapiext::set_unit_test_mode;
use rover_test_harness::descriptors::ProjectDescriptor;
use rover_test_harness::harness::{
    HighlightFlags, RsAnnotatorTestBase, RsInspectionsTestBase, RsTypificationTestBase,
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

fn check_errors(code: &str) {
    set_unit_test_mode(true);
    RsAnnotatorTestBase::with_annotators(&["RsErrorAnnotator"])
        .hooks(Arc::new(RoverEngine::new()))
        .descriptor(ProjectDescriptor::WithStdlib)
        .check_by_text_with(code, HighlightFlags::ERRORS);
}

const SERVICE: &str = r#"
    use std::future::Future;
    use std::pin::Pin;
    use std::task::{Context, Poll};
    pub trait Service {
        type Response;
        type Error;
        type Future: Future<Output = Result<Self::Response, Self::Error>>;
    }
"#;

#[test]
fn output_of_associated_type_bounded_in_trait() {
    typification().test_expr(&format!(
        r#"{SERVICE}
        fn out<F: Future>(f: F) -> F::Output {{ loop {{}} }}
        fn f<S: Service>(fut: S::Future) {{
            let r = out(fut);
            r;
          //^ Result<<S as Service>::Response, <S as Service>::Error>
        }}
    "#
    ));
}

#[test]
fn poll_of_associated_type_bounded_in_trait() {
    typification().test_expr(&format!(
        r#"{SERVICE}
        fn f<S: Service>(fut: Pin<&mut S::Future>, cx: &mut Context<'_>) {{
            let r = fut.poll(cx);
            r;
          //^ Poll<Result<<S as Service>::Response, <S as Service>::Error>>
        }}
    "#
    ));
}

#[test]
fn await_of_associated_type_bounded_in_trait() {
    typification().test_expr(&format!(
        r#"{SERVICE}
        async fn f<S: Service>(fut: S::Future) {{
            let r = fut.await;
            r;
          //^ Result<<S as Service>::Response, <S as Service>::Error>
        }}
    "#
    ));
}

#[test]
fn no_mismatch_when_mapping_poll_of_associated_type() {
    inspection("RsTypeCheckInspection").check_by_text(&format!(
        r#"{SERVICE}
        pub fn poll_mapped<S: Service>(fut: Pin<&mut S::Future>, cx: &mut Context<'_>) -> Poll<Result<String, S::Error>>
        where
            S::Response: ToString,
        {{
            fut.poll(cx).map(|result| result.map(|r| r.to_string()))
        }}
    "#
    ));
}

#[test]
fn item_of_into_iter_through_into_iterator_binding() {
    typification().test_expr(
        r#"
        fn f<I: IntoIterator<Item = char>>(it: I) {
            let x = it.into_iter().next().unwrap();
            x;
          //^ char
        }
    "#,
    );
}

#[test]
fn copy_item_of_into_iterator_binding_is_not_moved() {
    inspection("RsBorrowCheckerInspection").check_by_text(
        r#"
        #[derive(Clone, Copy)]
        pub struct Range { pub start: char, pub end: char }
        pub fn singles<I: IntoIterator<Item = char>>(it: I) -> Vec<Range> {
            it.into_iter().map(|ch| Range { start: ch, end: ch }).collect()
        }
    "#,
    );
}

#[test]
fn item_of_iterator_through_subtrait_bindings() {
    typification().test_expr(
        r#"
        fn f<J: DoubleEndedIterator<Item = u8> + ExactSizeIterator<Item = u8>>(mut j: J) {
            let x = j.next().unwrap();
            x;
          //^ u8
        }
    "#,
    );
}

#[test]
fn subtrait_bindings_satisfy_supertrait_impl_bounds() {
    check_errors(
        r#"
        pub struct Both<I, J>(I, J);
        impl<I: Iterator, J: Iterator<Item = I::Item>> Iterator for Both<I, J> {
            type Item = I::Item;
            fn next(&mut self) -> Option<I::Item> { self.0.next().or_else(|| self.1.next()) }
        }
        impl<I, J> DoubleEndedIterator for Both<I, J>
        where
            I: DoubleEndedIterator + ExactSizeIterator,
            J: DoubleEndedIterator<Item = I::Item> + ExactSizeIterator<Item = I::Item>,
        {
            fn next_back(&mut self) -> Option<I::Item> { self.1.next_back().or_else(|| self.0.next_back()) }
        }
    "#,
    );
}

const WRAP: &str = r#"
    pub struct Wrap<I>(I);
    impl<I: Iterator> Wrap<I> {
        pub fn new(iter: impl IntoIterator<IntoIter = I>) -> Self { Wrap(iter.into_iter()) }
    }
    impl<I: Iterator> Iterator for Wrap<I> {
        type Item = I::Item;
        fn next(&mut self) -> Option<I::Item> { self.0.next() }
    }
"#;

#[test]
fn type_parameter_inferred_through_impl_trait_binding() {
    typification().test_expr(&format!(
        r#"{WRAP}
        fn f(v: &[u8]) {{
            let w = Wrap::new(v.iter());
            w;
          //^ Wrap<Iter<u8>>
        }}
    "#
    ));
}

#[test]
fn closure_parameter_through_impl_trait_binding() {
    typification().test_expr(&format!(
        r#"{WRAP}
        fn f(v: &[String]) {{
            Wrap::new(v.iter()).map(|s| {{
                s;
              //^ &String
            }});
        }}
    "#
    ));
}

#[test]
fn fn_sugar_supertrait_binds_output() {
    inspection("RsWrongAssocTypeArgumentsInspection").check_by_text(
        r#"
        pub trait LayerFn<E, E2>: FnOnce(E) -> E2 + Send {
            fn clone_box(&self) -> Box<dyn LayerFn<E, E2>>;
        }
        pub fn apply<E, E2>(f: Box<dyn LayerFn<E, E2>>, e: E) -> E2 { f(e) }
    "#,
    );
}

#[test]
fn call_of_fn_sugar_supertrait_object() {
    typification().test_expr(
        r#"
        pub trait LayerFn<E, E2>: FnOnce(E) -> E2 {}
        pub fn apply(f: Box<dyn LayerFn<u8, u16>>) {
            let x = f(1);
            x;
          //^ u16
        }
    "#,
    );
}

#[test]
fn missing_assoc_type_of_plain_supertrait_is_still_reported() {
    inspection("RsWrongAssocTypeArgumentsInspection").check_by_text(
        r#"
        pub trait Foo { type Out; }
        pub trait Bar: Foo {}
        pub fn f(_: &dyn <error descr="The value of the associated type `Out` (from trait `Foo`) must be specified [E0191]">Bar</error>) {}
    "#,
    );
}

#[test]
fn associated_type_of_parameter_with_overlapping_subtraits_in_bound() {
    typification().test_expr(
        r#"
        fn f<I: DoubleEndedIterator + ExactSizeIterator, J: Iterator<Item = I::Item>>(mut j: J) {
            let x = j.next().unwrap();
            x;
          //^ <I as Iterator>::Item
        }
    "#,
    );
}

#[test]
fn binding_on_supertrait_is_not_required_on_object() {
    inspection("RsWrongAssocTypeArgumentsInspection").check_by_text(
        r#"
        pub trait Foo { type Out; }
        pub trait Bar: Foo<Out = u8> {}
        pub fn f(_: &dyn Bar) {}
    "#,
    );
}
