//! Regression tests for trait selection that never finished on diesel (QA round 4, R1): blanket
//! impls whose where clauses recurse through a type that doubles at every level, guarded by a
//! sibling bound that fails.

use std::sync::Arc;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use rover_base::cancel::{CancellationSource, Cancelled, with_cancellation_token};
use rover_base::openapiext::set_unit_test_mode;
use rover_test_harness::harness::{RsInspectionsTestBase, RsTypificationTestBase};

use crate::engine::RoverEngine;

/// The time a check may take in an unoptimized build on a loaded machine. Before the fix these
/// checks ran for hours.
const DEADLINE: Duration = Duration::from_secs(10);

/// Runs `check`, cancelling the analysis and failing once it takes longer than [`DEADLINE`].
#[track_caller]
fn within_deadline(what: &str, check: impl FnOnce()) {
    let source = CancellationSource::new();
    let token = source.token();
    let (done, finished) = mpsc::channel::<()>();
    let watchdog = thread::spawn(move || {
        if finished.recv_timeout(DEADLINE).is_err() {
            source.cancel();
        }
    });
    let start = Instant::now();
    let result = Cancelled::catch(std::panic::AssertUnwindSafe(|| {
        with_cancellation_token(token, check)
    }));
    let elapsed = start.elapsed();
    let _ = done.send(());
    watchdog.join().expect("watchdog thread");
    assert!(
        result.is_ok() && elapsed <= DEADLINE,
        "{what} took {elapsed:?}, more than {DEADLINE:?}"
    );
}

fn typification() -> RsTypificationTestBase {
    set_unit_test_mode(true);
    RsTypificationTestBase::new().hooks(Arc::new(RoverEngine::new()))
}

fn inspection(name: &str) -> RsInspectionsTestBase {
    set_unit_test_mode(true);
    RsInspectionsTestBase::with_inspection(name).hooks(Arc::new(RoverEngine::new()))
}

/// diesel's `BoxedDsl`: an impl for select statements and a blanket impl for tables that
/// delegates to the select statement of the table. For a select statement `S` the blanket impl
/// fails on `S: QueryRelation` (`S` is not a table), but its other where clause asks for
/// `SelectStatement<FromClause<S>, DefaultSelectClause<FromClause<S>>>: BoxedDsl`, which has
/// both impls as candidates again, with a self type twice the size.
const BOXED_DSL: &str = r#"
    pub trait Table {}
    pub trait QueryRelation {}
    impl<T: Table> QueryRelation for T {}
    pub trait Query {}
    pub trait AsQuery { type Query; }
    impl<T: Query> AsQuery for T { type Query = T; }
    pub struct FromClause<F>(F);
    pub struct DefaultSelectClause<F>(F);
    pub struct SelectStatement<F, S>(F, S);
    impl<F, S> Query for SelectStatement<F, S> {}
    pub trait Backend {}
    pub struct Sqlite;
    impl Backend for Sqlite {}
    pub struct Boxed<DB>(DB);
    pub trait BoxedDsl<DB> {
        type Output;
        fn into_boxed(self) -> Self::Output;
    }
    impl<F, S, DB: Backend> BoxedDsl<DB> for SelectStatement<FromClause<F>, S> {
        type Output = Boxed<DB>;
        fn into_boxed(self) -> Boxed<DB> { loop {} }
    }
    impl<T, DB> BoxedDsl<DB> for T
    where
        T: QueryRelation + AsQuery<Query = SelectStatement<FromClause<T>, DefaultSelectClause<FromClause<T>>>>,
        SelectStatement<FromClause<T>, DefaultSelectClause<FromClause<T>>>: BoxedDsl<DB>,
    {
        type Output = <SelectStatement<FromClause<T>, DefaultSelectClause<FromClause<T>>> as BoxedDsl<DB>>::Output;
        fn into_boxed(self) -> Self::Output { loop {} }
    }
    #[allow(non_camel_case_types)]
    pub struct table;
    impl Table for table {}
    impl AsQuery for table {
        type Query = SelectStatement<FromClause<table>, DefaultSelectClause<FromClause<table>>>;
    }
    pub type Select = SelectStatement<FromClause<table>, DefaultSelectClause<FromClause<table>>>;
"#;

#[test]
fn method_of_blanket_impl_with_doubling_where_clause_in_generic_fn() {
    let code = format!(
        "{BOXED_DSL}
        fn boxed<DB: Backend>(s: Select) -> Boxed<DB> {{
            let b = s.into_boxed();
            b
        }} //^ Boxed<DB>
        "
    );
    within_deadline("BoxedDsl method on a select statement", || {
        typification().test_expr(&code)
    });
}

#[test]
fn method_of_blanket_impl_with_doubling_where_clause() {
    let code = format!(
        "{BOXED_DSL}
        fn main() {{
            let s: Select = loop {{}};
            let b = BoxedDsl::<Sqlite>::into_boxed(s);
            let t = BoxedDsl::<Sqlite>::into_boxed(table);
            (b, t);
        }} //^ (Boxed<Sqlite>, Boxed<Sqlite>)
        "
    );
    within_deadline("BoxedDsl on a select statement and a table", || {
        typification().test_expr(&code)
    });
}

#[test]
fn no_type_errors_with_doubling_where_clause() {
    let code = format!(
        "{BOXED_DSL}
        fn boxed<DB: Backend>(s: Select) -> Boxed<DB> {{
            s.into_boxed()
        }}
        fn main() {{
            let b: Boxed<Sqlite> = table.into_boxed();
        }}
        "
    );
    within_deadline("type check of BoxedDsl calls", || {
        inspection("RsTypeCheckInspection").check_by_text(&code)
    });
}
