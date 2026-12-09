//! Ported from intellij-rust: src/test/kotlin/org/rust/stdext/AsyncValueTest.kt

use std::time::Duration;

use rover_base::stdext::completable_future::CompletableFuture;
use rover_base::stdext::concurrency::AsyncValue;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::register_ported;

fn test_async_value_is_thread_safe(_: &MethodContext<'_>) {
    for _ in 0..32 {
        let value = AsyncValue::new(0);
        let n = 16;
        let m = 16;
        std::thread::scope(|pool| {
            for _ in 0..n {
                pool.spawn(|| {
                    for _ in 0..m {
                        value.update_async(|v| {
                            let p = CompletableFuture::new();
                            std::thread::spawn({
                                let p = p.clone();
                                move || p.complete(v + 1)
                            });
                            p
                        });
                    }
                });
            }
        });
        let result = value
            .update_sync(|v| v)
            .get_timeout(Duration::from_secs(60))
            .expect("the updates complete");
        assert_eq!(value.current_state(), n * m);
        assert!(
            result == n * m,
            "Impossible: expected {}, got {result}",
            n * m
        );
    }
}

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(runner, "AsyncValueTest", [test_async_value_is_thread_safe]);
}
