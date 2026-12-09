//! Ported from intellij-rust: src/main/kotlin/org/rust/stdext/SynchronizedCancellableLazy.kt

use std::fmt;
use std::sync::OnceLock;

use parking_lot::Mutex;

use crate::stdext::concurrency::with_lock_and_checking_cancelled;

/// A lazily initialized value whose initialization may be cancelled.
///
/// Unlike `OnceLock::get_or_init`, threads waiting for another thread's initializer keep
/// checking the cancellation of their active token. If the initializer unwinds (e.g. with
/// `Cancelled`), the lock is released and the value stays uninitialized, so a later call
/// retries the initialization.
pub struct CancellableOnceLock<T> {
    value: OnceLock<T>,
    lock: Mutex<()>,
}

impl<T> CancellableOnceLock<T> {
    pub const fn new() -> CancellableOnceLock<T> {
        CancellableOnceLock {
            value: OnceLock::new(),
            lock: Mutex::new(()),
        }
    }

    pub fn get(&self) -> Option<&T> {
        self.value.get()
    }

    pub fn is_initialized(&self) -> bool {
        self.value.get().is_some()
    }

    pub fn get_or_init(&self, initializer: impl FnOnce() -> T) -> &T {
        if let Some(value) = self.value.get() {
            return value;
        }
        with_lock_and_checking_cancelled(&self.lock, |_| self.value.get_or_init(initializer))
    }
}

impl<T> Default for CancellableOnceLock<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: fmt::Debug> fmt::Debug for CancellableOnceLock<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.value.get() {
            Some(value) => value.fmt(f),
            None => f.write_str("Lazy value not initialized yet."),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::panic::AssertUnwindSafe;
    use std::sync::Arc;
    use std::sync::mpsc;
    use std::thread;

    use super::*;
    use crate::cancel::{CancellationSource, Cancelled, with_cancellation_token};

    #[test]
    fn cancelled_initialization_is_retried() {
        let lazy = CancellableOnceLock::new();
        let result = Cancelled::catch(AssertUnwindSafe(|| {
            lazy.get_or_init(|| -> i32 { Cancelled::throw() });
        }));
        assert_eq!(result, Err(Cancelled));
        assert!(!lazy.is_initialized());
        assert!(lazy.lock.try_lock().is_some());

        assert_eq!(*lazy.get_or_init(|| 42), 42);
        assert_eq!(*lazy.get_or_init(|| unreachable!()), 42);
        assert_eq!(format!("{lazy:?}"), "42");
    }

    #[test]
    fn waiting_thread_observes_cancellation() {
        let lazy = Arc::new(CancellableOnceLock::new());
        let (started_sender, started) = mpsc::channel();
        let (release, release_receiver) = mpsc::channel::<()>();

        let initializer = thread::spawn({
            let lazy = lazy.clone();
            move || {
                *lazy.get_or_init(|| {
                    started_sender.send(()).unwrap();
                    release_receiver.recv().unwrap();
                    1
                })
            }
        });
        started.recv().unwrap();

        let source = CancellationSource::new();
        source.cancel();
        let waiter = with_cancellation_token(source.token(), || {
            Cancelled::catch(AssertUnwindSafe(|| *lazy.get_or_init(|| 2)))
        });
        assert_eq!(waiter, Err(Cancelled));

        release.send(()).unwrap();
        assert_eq!(initializer.join().unwrap(), 1);
        assert_eq!(lazy.get(), Some(&1));
    }
}
