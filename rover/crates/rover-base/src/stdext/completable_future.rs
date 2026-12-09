//! Ported from intellij-rust: src/main/kotlin/org/rust/stdext/CompletableFuture.kt

use std::any::Any;
use std::fmt;
use std::panic::{self, AssertUnwindSafe};
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::{Condvar, Mutex};

use crate::cancel::Cancelled;

#[derive(Debug, Clone, thiserror::Error)]
pub enum FutureError {
    #[error("computation was cancelled")]
    Cancelled,
    #[error("timed out waiting for the computation")]
    TimedOut,
    #[error(transparent)]
    Failed(Arc<anyhow::Error>),
}

impl FutureError {
    pub fn failed(error: anyhow::Error) -> FutureError {
        FutureError::Failed(Arc::new(error))
    }

    /// Converts the payload of a caught panic, keeping cancellations distinguishable.
    pub fn from_panic(payload: Box<dyn Any + Send>) -> FutureError {
        if Cancelled::is_cancelled_payload(payload.as_ref()) {
            return FutureError::Cancelled;
        }
        let message = payload
            .downcast_ref::<&str>()
            .map(|message| message.to_string())
            .or_else(|| payload.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "computation panicked".to_owned());
        FutureError::failed(anyhow::anyhow!(message))
    }
}

type Outcome<T> = Result<T, FutureError>;
type Callback<T> = Box<dyn FnOnce(&Outcome<T>) + Send>;

enum State<T> {
    Pending(Vec<Callback<T>>),
    Done(Arc<Outcome<T>>),
}

struct Shared<T> {
    state: Mutex<State<T>>,
    done: Condvar,
}

/// A value that is completed exactly once, possibly from another thread, which can be waited
/// for or observed with callbacks.
pub struct CompletableFuture<T> {
    shared: Arc<Shared<T>>,
}

impl<T> Clone for CompletableFuture<T> {
    fn clone(&self) -> Self {
        CompletableFuture {
            shared: self.shared.clone(),
        }
    }
}

impl<T: Clone + Send + Sync + 'static> CompletableFuture<T> {
    pub fn new() -> CompletableFuture<T> {
        CompletableFuture {
            shared: Arc::new(Shared {
                state: Mutex::new(State::Pending(Vec::new())),
                done: Condvar::new(),
            }),
        }
    }

    pub fn completed(value: T) -> CompletableFuture<T> {
        let future = CompletableFuture::new();
        future.complete(value);
        future
    }

    pub fn failed(error: FutureError) -> CompletableFuture<T> {
        let future = CompletableFuture::new();
        future.complete_exceptionally(error);
        future
    }

    /// Returns `false` if the future was already completed.
    pub fn complete(&self, value: T) -> bool {
        self.finish(Ok(value))
    }

    /// Returns `false` if the future was already completed.
    pub fn complete_exceptionally(&self, error: FutureError) -> bool {
        self.finish(Err(error))
    }

    fn finish(&self, outcome: Outcome<T>) -> bool {
        let outcome = Arc::new(outcome);
        let callbacks = {
            let mut state = self.shared.state.lock();
            let State::Pending(callbacks) = &mut *state else {
                return false;
            };
            let callbacks = std::mem::take(callbacks);
            *state = State::Done(outcome.clone());
            callbacks
        };
        self.shared.done.notify_all();
        for callback in callbacks {
            callback(&outcome);
        }
        true
    }

    pub fn is_done(&self) -> bool {
        matches!(*self.shared.state.lock(), State::Done(_))
    }

    /// Runs `callback` once the future completes, immediately on the calling thread if it
    /// already has, otherwise on the completing thread.
    pub fn when_complete(&self, callback: impl FnOnce(&Result<T, FutureError>) + Send + 'static) {
        let outcome = {
            let mut state = self.shared.state.lock();
            match &mut *state {
                State::Pending(callbacks) => {
                    callbacks.push(Box::new(callback));
                    return;
                }
                State::Done(outcome) => outcome.clone(),
            }
        };
        callback(&outcome);
    }

    /// Blocks until the future completes.
    pub fn get(&self) -> Result<T, FutureError> {
        let mut state = self.shared.state.lock();
        loop {
            if let State::Done(outcome) = &*state {
                return (**outcome).clone();
            }
            self.shared.done.wait(&mut state);
        }
    }

    /// Blocks until the future completes or `timeout` elapses.
    pub fn get_timeout(&self, timeout: Duration) -> Result<T, FutureError> {
        let deadline = Instant::now() + timeout;
        let mut state = self.shared.state.lock();
        loop {
            if let State::Done(outcome) = &*state {
                return (**outcome).clone();
            }
            if self
                .shared
                .done
                .wait_until(&mut state, deadline)
                .timed_out()
            {
                return Err(FutureError::TimedOut);
            }
        }
    }

    /// Like [`get`](Self::get), but resumes a cancellation of the computation as a
    /// [`Cancelled`] unwind in the calling thread.
    pub fn get_with_rethrow(&self) -> Result<T, FutureError> {
        match self.get() {
            Err(FutureError::Cancelled) => Cancelled::throw(),
            outcome => outcome,
        }
    }
}

impl<T: Clone + Send + Sync + 'static> Default for CompletableFuture<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> fmt::Debug for CompletableFuture<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let done = matches!(*self.shared.state.lock(), State::Done(_));
        f.debug_struct("CompletableFuture")
            .field("done", &done)
            .finish()
    }
}

/// Runs submitted tasks, e.g. on a thread pool.
pub trait Executor {
    fn execute(&self, task: Box<dyn FnOnce() + Send>);
}

impl<F: Fn(Box<dyn FnOnce() + Send>)> Executor for F {
    fn execute(&self, task: Box<dyn FnOnce() + Send>) {
        self(task)
    }
}

/// Computes `supplier` on `executor`. A panic in `supplier` fails the future instead of
/// propagating.
pub fn supply_async<T: Clone + Send + Sync + 'static>(
    executor: &dyn Executor,
    supplier: impl FnOnce() -> T + Send + 'static,
) -> CompletableFuture<T> {
    let future = CompletableFuture::new();
    executor.execute(Box::new({
        let future = future.clone();
        move || match panic::catch_unwind(AssertUnwindSafe(supplier)) {
            Ok(value) => {
                future.complete(value);
            }
            Err(payload) => {
                future.complete_exceptionally(FutureError::from_panic(payload));
            }
        }
    }));
    future
}

#[cfg(test)]
mod tests {
    use std::thread;

    use super::*;

    fn spawn_executor(task: Box<dyn FnOnce() + Send>) {
        thread::spawn(task);
    }

    #[test]
    fn supply_async_completes() {
        let future = supply_async(&spawn_executor, || 40 + 2);
        assert_eq!(future.get().ok(), Some(42));
        assert!(future.is_done());
        assert!(!future.complete(0));
    }

    #[test]
    fn supply_async_reports_failures() {
        let failed = supply_async(&spawn_executor, || -> i32 { panic!("boom") });
        assert!(
            matches!(failed.get(), Err(FutureError::Failed(error)) if error.to_string() == "boom")
        );

        let cancelled = supply_async(&spawn_executor, || -> i32 { Cancelled::throw() });
        assert!(matches!(cancelled.get(), Err(FutureError::Cancelled)));
        assert_eq!(
            Cancelled::catch(AssertUnwindSafe(|| cancelled.get_with_rethrow().ok())),
            Err(Cancelled)
        );
    }

    #[test]
    fn callbacks_and_timeouts() {
        let future = CompletableFuture::<i32>::new();
        assert!(matches!(
            future.get_timeout(Duration::from_millis(1)),
            Err(FutureError::TimedOut)
        ));

        let (sender, receiver) = std::sync::mpsc::channel();
        future.when_complete(move |outcome| sender.send(outcome.clone().ok()).unwrap());
        future.complete(7);
        assert_eq!(receiver.recv().unwrap(), Some(7));

        let (sender, receiver) = std::sync::mpsc::channel();
        future.when_complete(move |outcome| sender.send(outcome.clone().ok()).unwrap());
        assert_eq!(receiver.try_recv().unwrap(), Some(7));
    }
}
