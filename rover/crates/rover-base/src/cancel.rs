use std::cell::RefCell;
use std::fmt;
use std::panic::{self, UnwindSafe};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// The unwind payload of a cancelled computation, the equivalent of IntelliJ's
/// `ProcessCanceledException`.
///
/// Cancellation unwinds with `std::panic::resume_unwind`, which skips the panic hook, and is
/// caught at query and request boundaries with [`Cancelled::catch`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Cancelled;

impl Cancelled {
    pub fn throw() -> ! {
        panic::resume_unwind(Box::new(Cancelled))
    }

    /// Runs `f`, converting a cancellation unwind into `Err(Cancelled)`. Other panics keep
    /// unwinding.
    pub fn catch<T>(f: impl FnOnce() -> T + UnwindSafe) -> Result<T, Cancelled> {
        panic::catch_unwind(f).map_err(|payload| match payload.downcast::<Cancelled>() {
            Ok(_) => Cancelled,
            Err(payload) => panic::resume_unwind(payload),
        })
    }

    /// Whether a panic payload caught with `catch_unwind` is a cancellation.
    pub fn is_cancelled_payload(payload: &(dyn std::any::Any + Send)) -> bool {
        payload.is::<Cancelled>()
    }
}

impl fmt::Display for Cancelled {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("computation was cancelled")
    }
}

impl std::error::Error for Cancelled {}

/// A cheap, cloneable handle observing whether its [`CancellationSource`] was cancelled.
#[derive(Clone, Default)]
pub struct CancellationToken {
    flag: Option<Arc<AtomicBool>>,
}

impl CancellationToken {
    /// A token that is never cancelled.
    pub const fn never() -> CancellationToken {
        CancellationToken { flag: None }
    }

    pub fn is_cancelled(&self) -> bool {
        self.flag
            .as_ref()
            .is_some_and(|flag| flag.load(Ordering::Acquire))
    }
}

impl fmt::Debug for CancellationToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CancellationToken")
            .field("cancelled", &self.is_cancelled())
            .finish()
    }
}

/// The owner side of a cancellation flag; cancelling it is observed by all its tokens.
#[derive(Default)]
pub struct CancellationSource {
    flag: Arc<AtomicBool>,
}

impl CancellationSource {
    pub fn new() -> CancellationSource {
        CancellationSource::default()
    }

    pub fn token(&self) -> CancellationToken {
        CancellationToken {
            flag: Some(self.flag.clone()),
        }
    }

    pub fn cancel(&self) {
        self.flag.store(true, Ordering::Release);
    }

    pub fn is_cancelled(&self) -> bool {
        self.flag.load(Ordering::Acquire)
    }
}

impl fmt::Debug for CancellationSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CancellationSource")
            .field("cancelled", &self.is_cancelled())
            .finish()
    }
}

/// Unwinds with [`Cancelled`] if `token` was cancelled.
pub fn check_canceled(token: &CancellationToken) {
    if token.is_cancelled() {
        Cancelled::throw();
    }
}

thread_local! {
    static CURRENT_TOKEN: RefCell<CancellationToken> = const { RefCell::new(CancellationToken::never()) };
}

/// Restores the previously active token when dropped, including during unwinding.
struct CurrentTokenGuard {
    previous: CancellationToken,
}

impl Drop for CurrentTokenGuard {
    fn drop(&mut self) {
        let previous = std::mem::take(&mut self.previous);
        CURRENT_TOKEN.with(|current| *current.borrow_mut() = previous);
    }
}

/// Runs `f` with `token` as the active token of the current thread, observed by
/// [`check_canceled_current`].
pub fn with_cancellation_token<R>(token: CancellationToken, f: impl FnOnce() -> R) -> R {
    let previous = CURRENT_TOKEN.with(|current| current.replace(token));
    let _guard = CurrentTokenGuard { previous };
    f()
}

/// The active token of the current thread, for handing over to worker threads.
pub fn current_cancellation_token() -> CancellationToken {
    CURRENT_TOKEN.with(|current| current.borrow().clone())
}

/// Unwinds with [`Cancelled`] if the active token of the current thread was cancelled. The
/// equivalent of `ProgressManager.checkCanceled()`.
pub fn check_canceled_current() {
    if CURRENT_TOKEN.with(|current| current.borrow().is_cancelled()) {
        Cancelled::throw();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_cancels_tokens() {
        let source = CancellationSource::new();
        let token = source.token();
        assert!(!token.is_cancelled());
        check_canceled(&token);
        source.cancel();
        assert!(token.is_cancelled());
        assert!(source.token().is_cancelled());
        assert_eq!(Cancelled::catch(|| check_canceled(&token)), Err(Cancelled));
        assert!(!CancellationToken::never().is_cancelled());
    }

    #[test]
    fn active_token_is_restored_after_unwind() {
        let outer = CancellationSource::new();
        let inner = CancellationSource::new();
        inner.cancel();

        with_cancellation_token(outer.token(), || {
            let result = Cancelled::catch(|| {
                with_cancellation_token(inner.token(), || {
                    check_canceled_current();
                    unreachable!("cancelled token must unwind");
                })
            });
            assert_eq!(result, Err(Cancelled));
            assert!(!current_cancellation_token().is_cancelled());
            check_canceled_current();

            outer.cancel();
            assert_eq!(Cancelled::catch(check_canceled_current), Err(Cancelled));
        });

        assert!(current_cancellation_token().flag.is_none());
        check_canceled_current();
    }

    #[test]
    fn catch_propagates_foreign_panics() {
        let result = panic::catch_unwind(|| Cancelled::catch(|| panic!("boom")));
        let payload = result.expect_err("foreign panic must propagate");
        assert!(!Cancelled::is_cancelled_payload(payload.as_ref()));
    }
}
