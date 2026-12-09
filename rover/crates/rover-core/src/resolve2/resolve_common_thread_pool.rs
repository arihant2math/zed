//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve2/ResolveCommonThreadPool.kt

use std::sync::LazyLock;

const THREAD_NAME_PREFIX: &str = "Rust-resolve-thread-";

/// The thread pool used to build def maps.
///
/// We must use a separate pool because the global rayon pool is shared with unrelated work,
/// and a rayon thread can start executing another task while joining.
pub struct ResolveCommonThreadPool {
    pool: rayon::ThreadPool,
}

impl ResolveCommonThreadPool {
    fn create_pool() -> rayon::ThreadPool {
        let parallelism = std::thread::available_parallelism().map_or(1, |it| it.get());
        rayon::ThreadPoolBuilder::new()
            .num_threads(parallelism)
            .thread_name(|index| format!("{THREAD_NAME_PREFIX}{index}"))
            .build()
            .expect("failed to create the resolve thread pool")
    }

    pub fn get() -> &'static rayon::ThreadPool {
        static INSTANCE: LazyLock<ResolveCommonThreadPool> =
            LazyLock::new(|| ResolveCommonThreadPool {
                pool: ResolveCommonThreadPool::create_pool(),
            });
        &INSTANCE.pool
    }
}
