//! Ported from intellij-rust: src/main/kotlin/org/rust/stdext/Concurrency.kt

use std::collections::VecDeque;
use std::fmt;
use std::panic::{self, AssertUnwindSafe};
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::{Condvar, Mutex, MutexGuard, RwLock};

use crate::cancel::check_canceled_current;
use crate::stdext::completable_future::{CompletableFuture, FutureError};

const CANCELLATION_CHECK_INTERVAL: Duration = Duration::from_millis(10);

type Update<T> = Box<dyn FnOnce(T) -> CompletableFuture<()> + Send>;

/// A value updated by a queue of possibly asynchronous updaters. Each updater receives the
/// value produced by the previous one and the next updater only starts once the future of the
/// previous one completes.
pub struct AsyncValue<T> {
    inner: Arc<AsyncValueInner<T>>,
}

struct AsyncValueInner<T> {
    current: RwLock<T>,
    queue: Mutex<UpdateQueue<T>>,
}

struct UpdateQueue<T> {
    updates: VecDeque<Update<T>>,
    running: bool,
}

impl<T: Clone + Send + Sync + 'static> AsyncValue<T> {
    pub fn new(initial: T) -> AsyncValue<T> {
        AsyncValue {
            inner: Arc::new(AsyncValueInner {
                current: RwLock::new(initial),
                queue: Mutex::new(UpdateQueue {
                    updates: VecDeque::new(),
                    running: false,
                }),
            }),
        }
    }

    pub fn current_state(&self) -> T {
        self.inner.current.read().clone()
    }

    pub fn update_async(
        &self,
        updater: impl FnOnce(T) -> CompletableFuture<T> + Send + 'static,
    ) -> CompletableFuture<T> {
        let result = CompletableFuture::new();
        let update: Update<T> = Box::new({
            let inner = self.inner.clone();
            let result = result.clone();
            move |current| {
                let next = panic::catch_unwind(AssertUnwindSafe(|| updater(current)))
                    .unwrap_or_else(|payload| {
                        CompletableFuture::failed(FutureError::from_panic(payload))
                    });
                let done = CompletableFuture::new();
                next.when_complete({
                    let done = done.clone();
                    move |outcome| {
                        match outcome {
                            Ok(next) => {
                                *inner.current.write() = next.clone();
                                result.complete(next.clone());
                            }
                            Err(error) => {
                                if !matches!(error, FutureError::Cancelled) {
                                    tracing::error!("AsyncValue update failed: {error:#}");
                                }
                                result.complete_exceptionally(error.clone());
                            }
                        }
                        done.complete(());
                    }
                });
                done
            }
        });
        self.inner.queue.lock().updates.push_back(update);
        AsyncValueInner::start_update_processing(&self.inner);
        result
    }

    pub fn update_sync(
        &self,
        updater: impl FnOnce(T) -> T + Send + 'static,
    ) -> CompletableFuture<T> {
        self.update_async(|current| CompletableFuture::completed(updater(current)))
    }
}

impl<T: Clone + Send + Sync + 'static> AsyncValueInner<T> {
    fn start_update_processing(this: &Arc<Self>) {
        let next_update = {
            let mut queue = this.queue.lock();
            if queue.running {
                return;
            }
            let Some(next_update) = queue.updates.pop_front() else {
                return;
            };
            queue.running = true;
            next_update
        };
        let current = this.current.read().clone();
        next_update(current).when_complete({
            let this = this.clone();
            move |_| {
                this.stop_update_processing();
                AsyncValueInner::start_update_processing(&this);
            }
        });
    }

    fn stop_update_processing(&self) {
        let mut queue = self.queue.lock();
        debug_assert!(queue.running);
        queue.running = false;
    }
}

impl<T: fmt::Debug> fmt::Debug for AsyncValue<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AsyncValue")
            .field("current", &*self.inner.current.read())
            .finish()
    }
}

impl<T: Clone + Send + Sync + 'static> CompletableFuture<T> {
    /// Waits for the future for at most `timeout`, checking the cancellation of the active
    /// token while waiting.
    pub fn get_with_check_canceled(&self, timeout: Duration) -> Result<T, FutureError> {
        let deadline = Instant::now() + timeout;
        loop {
            match self.get_timeout(CANCELLATION_CHECK_INTERVAL) {
                Err(FutureError::TimedOut) => {
                    check_canceled_current();
                    if Instant::now() >= deadline {
                        return Err(FutureError::TimedOut);
                    }
                }
                outcome => return outcome,
            }
        }
    }
}

/// Runs `action` under `lock`, checking the cancellation of the active token while waiting for
/// the lock.
pub fn with_lock_and_checking_cancelled<T, R>(
    lock: &Mutex<T>,
    action: impl FnOnce(&mut T) -> R,
) -> R {
    loop {
        if let Some(mut guard) = lock.try_lock_for(CANCELLATION_CHECK_INTERVAL) {
            return action(&mut guard);
        }
        check_canceled_current();
    }
}

/// Waits for `condition` to be notified, checking the cancellation of the active token while
/// waiting.
pub fn await_with_check_cancelled<T>(condition: &Condvar, guard: &mut MutexGuard<'_, T>) {
    while condition
        .wait_for(guard, CANCELLATION_CHECK_INTERVAL)
        .timed_out()
    {
        check_canceled_current();
    }
}

#[cfg(test)]
mod tests {
    use std::thread;

    use super::*;
    use crate::cancel::{CancellationSource, Cancelled, with_cancellation_token};

    #[test]
    fn async_value_is_thread_safe() {
        for _ in 0..4 {
            let value = Arc::new(AsyncValue::new(0));
            let (n, m) = (8, 16);
            let workers: Vec<_> = (0..n)
                .map(|_| {
                    let value = value.clone();
                    thread::spawn(move || {
                        for _ in 0..m {
                            value.update_async(|v| {
                                let future = CompletableFuture::new();
                                thread::spawn({
                                    let future = future.clone();
                                    move || future.complete(v + 1)
                                });
                                future
                            });
                        }
                    })
                })
                .collect();
            for worker in workers {
                worker.join().unwrap();
            }
            let result = value
                .update_sync(|v| v)
                .get_timeout(Duration::from_secs(60));
            assert_eq!(result.ok(), Some(n * m));
            assert_eq!(value.current_state(), n * m);
        }
    }

    #[test]
    fn failed_update_does_not_block_queue() {
        let value = AsyncValue::new(1);
        let failed = value.update_sync(|_| -> i32 { Cancelled::throw() });
        assert!(matches!(failed.get(), Err(FutureError::Cancelled)));
        assert_eq!(value.update_sync(|v| v + 1).get().ok(), Some(2));
        assert_eq!(value.current_state(), 2);
    }

    #[test]
    fn waiting_checks_cancellation() {
        let lock = Mutex::new(());
        let condition = Condvar::new();
        let future = CompletableFuture::<i32>::new();
        let source = CancellationSource::new();
        source.cancel();

        let guard = lock.lock();
        with_cancellation_token(source.token(), || {
            assert_eq!(
                Cancelled::catch(AssertUnwindSafe(|| with_lock_and_checking_cancelled(
                    &lock,
                    |_| ()
                ))),
                Err(Cancelled)
            );
            assert_eq!(
                Cancelled::catch(AssertUnwindSafe(
                    || future.get_with_check_canceled(Duration::from_secs(60))
                ))
                .map(|r| r.ok()),
                Err(Cancelled)
            );
        });
        drop(guard);

        let mut guard = lock.lock();
        with_cancellation_token(source.token(), || {
            let result = Cancelled::catch(AssertUnwindSafe(|| {
                await_with_check_cancelled(&condition, &mut guard)
            }));
            assert_eq!(result, Err(Cancelled));
        });
        assert!(matches!(
            future.get_with_check_canceled(Duration::from_millis(20)),
            Err(FutureError::TimedOut)
        ));
    }
}
