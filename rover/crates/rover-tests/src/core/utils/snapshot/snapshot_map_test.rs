//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/utils/snapshot/SnapshotMapTest.kt

use rover_core::utils::snapshot::{SnapshotMap, Snapshotable};
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::register_ported;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Key;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Value {
    Value1,
    Value2,
}

fn test_simple_insert(_: &MethodContext<'_>) {
    let map = SnapshotMap::new();
    map.set(Key, Value::Value1);
    assert_eq!(map.get(&Key), Some(Value::Value1));
}

fn test_snapshot_rollback_insert(_: &MethodContext<'_>) {
    let map = SnapshotMap::new();
    let mut snapshot = map.start_snapshot();
    map.set(Key, Value::Value1);
    assert_eq!(map.get(&Key), Some(Value::Value1));
    snapshot.rollback();
    assert_eq!(map.get(&Key), None);
}

fn test_snapshot_rollback_overwrite(_: &MethodContext<'_>) {
    let map = SnapshotMap::new();
    map.set(Key, Value::Value1);
    let mut snapshot = map.start_snapshot();
    map.set(Key, Value::Value2);
    assert_eq!(map.get(&Key), Some(Value::Value2));
    snapshot.rollback();
    assert_eq!(map.get(&Key), Some(Value::Value1));
}

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(
        runner,
        "SnapshotMapTest",
        [
            test_simple_insert,
            test_snapshot_rollback_insert,
            test_snapshot_rollback_overwrite
        ]
    );
}
