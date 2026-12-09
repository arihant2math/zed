//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/utils/snapshot/SnapshotListTest.kt

use rover_core::utils::snapshot::{SnapshotList, Snapshotable};
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::register_ported;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Value {
    Value1,
    Value2,
}

fn to_list(list: &SnapshotList<Value>) -> Vec<Value> {
    list.iter().collect()
}

fn test_simple_add(_: &MethodContext<'_>) {
    let list = SnapshotList::new();
    list.add(Value::Value1);
    assert_eq!(to_list(&list), [Value::Value1]);
}

fn test_snapshot_rollback_add_1(_: &MethodContext<'_>) {
    let list = SnapshotList::new();
    let mut snapshot = list.start_snapshot();
    list.add(Value::Value1);
    snapshot.rollback();
    assert!(list.is_empty());
}

fn test_snapshot_rollback_add_2(_: &MethodContext<'_>) {
    let list = SnapshotList::new();
    list.add(Value::Value1);
    let mut snapshot = list.start_snapshot();
    list.add(Value::Value2);
    assert_eq!(to_list(&list), [Value::Value1, Value::Value2]);
    snapshot.rollback();
    assert_eq!(to_list(&list), [Value::Value1]);
}

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(
        runner,
        "SnapshotListTest",
        [
            test_simple_add,
            test_snapshot_rollback_add_1,
            test_snapshot_rollback_add_2
        ]
    );
}
