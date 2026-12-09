//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/type/RsUnificationTableTest.kt

use rover_core::types::infer::UnificationTable;
use rover_core::types::ty::IntVar;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::register_ported;

#[derive(Debug, Clone, PartialEq)]
struct Value;

type Table = UnificationTable<IntVar, Value>;

fn check_without_snapshot(table: &Table, action: &dyn Fn(&Table, &IntVar)) -> IntVar {
    let ty = IntVar::new();
    action(table, &ty);
    assert_eq!(table.find_value(&ty), Some(Value));
    ty
}

fn check_snapshot_commit(table: &Table, action: impl FnOnce() -> IntVar) {
    let mut snapshot = table.start_snapshot();
    let ty = action();
    snapshot.commit();
    assert_eq!(table.find_value(&ty), Some(Value));
}

fn check_snapshot_rollback(table: &Table, action: impl FnOnce() -> IntVar) {
    let mut snapshot = table.start_snapshot();
    let ty = action();
    snapshot.rollback();
    assert_eq!(table.find_value(&ty), None);
}

fn check_different_snapshot_states(action: &dyn Fn(&Table, &IntVar)) {
    let table = &Table::new();
    check_without_snapshot(table, action);
    check_snapshot_commit(table, || check_without_snapshot(table, action));
    check_snapshot_rollback(table, || check_without_snapshot(table, action));

    // snapshot-snapshot-commit-commit
    check_snapshot_commit(table, || {
        check_without_snapshot(table, &|table, ty| {
            table.unify_var_value(ty, Value);
            check_snapshot_commit(table, || check_without_snapshot(table, action));
        })
    });

    // snapshot-snapshot-rollback-commit
    check_snapshot_commit(table, || {
        check_without_snapshot(table, &|table, ty| {
            table.unify_var_value(ty, Value);
            check_snapshot_rollback(table, || check_without_snapshot(table, action));
        })
    });

    // snapshot-snapshot-commit-rollback
    check_snapshot_rollback(table, || {
        check_without_snapshot(table, &|table, ty| {
            table.unify_var_value(ty, Value);
            check_snapshot_commit(table, || check_without_snapshot(table, action));
        })
    });

    // snapshot-snapshot-rollback-rollback
    check_snapshot_rollback(table, || {
        check_without_snapshot(table, &|table, ty| {
            table.unify_var_value(ty, Value);
            check_snapshot_rollback(table, || check_without_snapshot(table, action));
        })
    });
}

fn test_unifyvarvalue(_: &MethodContext<'_>) {
    check_different_snapshot_states(&|table, a| table.unify_var_value(a, Value));
}

fn test_unifyvarvar_first(_: &MethodContext<'_>) {
    check_different_snapshot_states(&|table, a| {
        let b = IntVar::new();
        table.unify_var_var(a, &b);
        table.unify_var_value(&b, Value);
    });
}

fn test_unifyvarvar_last(_: &MethodContext<'_>) {
    check_different_snapshot_states(&|table, a| {
        let b = IntVar::new();
        table.unify_var_value(&b, Value);
        table.unify_var_var(a, &b);
    });
}

fn test_3_vars(_: &MethodContext<'_>) {
    check_different_snapshot_states(&|table, a| {
        let (b, c) = (IntVar::new(), IntVar::new());
        table.unify_var_var(a, &b);
        table.unify_var_var(&b, &c);
        table.unify_var_value(&c, Value);
    });
}

fn test_clusters(_: &MethodContext<'_>) {
    check_different_snapshot_states(&|table, a| {
        let (b, c, d) = (IntVar::new(), IntVar::new(), IntVar::new());
        table.unify_var_var(a, &b);
        table.unify_var_var(&c, &d);
        table.unify_var_value(&d, Value);
        table.unify_var_var(&b, &c);
    });
}

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(
        runner,
        "RsUnificationTableTest",
        [
            test_unifyvarvalue,
            test_unifyvarvar_first,
            test_unifyvarvar_last,
            test_3_vars,
            test_clusters
        ]
    );
}
