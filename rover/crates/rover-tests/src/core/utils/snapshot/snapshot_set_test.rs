//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/utils/snapshot/SnapshotSetTest.kt

use rover_core::utils::snapshot::{SnapshotSet, Snapshotable};
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::register_ported;
use rustc_hash::FxHashSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Value {
    Value1,
    Value2,
}

fn to_set(set: &SnapshotSet<Value>) -> FxHashSet<Value> {
    set.borrow().iter().copied().collect()
}

fn set_of(values: &[Value]) -> FxHashSet<Value> {
    values.iter().copied().collect()
}

fn test_simple_add(_: &MethodContext<'_>) {
    let set = SnapshotSet::new();
    set.add(Value::Value1);
    set.add(Value::Value2);
    set.add(Value::Value1);
    assert_eq!(set.len(), 2);
    assert!(set.borrow().contains(&Value::Value1));
    assert!(set.borrow().contains(&Value::Value2));
}

fn test_snapshot_rollback_add_1(_: &MethodContext<'_>) {
    let set = SnapshotSet::new();
    let mut snapshot = set.start_snapshot();
    set.add(Value::Value1);
    snapshot.rollback();
    assert!(set.is_empty());
}

fn test_snapshot_rollback_add_2(_: &MethodContext<'_>) {
    let set = SnapshotSet::new();
    set.add(Value::Value1);
    let mut snapshot = set.start_snapshot();
    set.add(Value::Value2);
    assert_eq!(to_set(&set), set_of(&[Value::Value1, Value::Value2]));
    snapshot.rollback();
    assert_eq!(to_set(&set), set_of(&[Value::Value1]));
}

fn test_snapshot_rollback_add_3(_: &MethodContext<'_>) {
    let set = SnapshotSet::new();
    set.add(Value::Value1);
    let mut snapshot = set.start_snapshot();
    set.add(Value::Value1);
    assert_eq!(to_set(&set), set_of(&[Value::Value1]));
    snapshot.rollback();
    assert_eq!(to_set(&set), set_of(&[Value::Value1]));
}

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(
        runner,
        "SnapshotSetTest",
        [
            test_simple_add,
            test_snapshot_rollback_add_1,
            test_snapshot_rollback_add_2,
            test_snapshot_rollback_add_3
        ]
    );
}
