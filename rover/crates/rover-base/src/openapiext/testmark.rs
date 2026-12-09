//! Ported from intellij-rust: src/main/kotlin/org/rust/openapiext/Testmark.kt

use std::backtrace::Backtrace;
use std::cell::RefCell;
use std::ops::Not;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use parking_lot::Mutex;

/// Testmarks allow easy navigation between code and tests: to find a relevant test for some
/// piece of logic, and to find the precise condition which is supposed to be tested by a
/// particular test. In a sense, testmarks are a hand-made artisanal code-coverage tool.
///
/// Define a testmark as a static value and call [`Testmark::hit`] in production code:
///
/// ```
/// use rover_base::openapiext::{Testmark, TestmarkPred};
///
/// pub static EMPTY_FROBNICATOR: Testmark = Testmark::new("EmptyFrobnicator");
///
/// fn frobnicate(frobnicator: &[u8]) {
///     if frobnicator.is_empty() {
///         EMPTY_FROBNICATOR.hit();
///     }
/// }
///
/// EMPTY_FROBNICATOR.check_hit(|| frobnicate(&[]));
/// ```
///
/// Hits are tracked per checking thread, so tests running in parallel do not interfere. Work
/// moved to other threads must carry the [`TestmarkScope`] along.
#[derive(Debug)]
pub struct Testmark {
    name: &'static str,
}

#[derive(Debug)]
struct Session {
    name: &'static str,
    hit_at: Mutex<Option<Backtrace>>,
}

/// The number of sessions checking a testmark on any thread, so that [`Testmark::hit`] stays
/// cheap outside of tests.
static ACTIVE_SESSIONS: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    static SESSIONS: RefCell<Vec<Arc<Session>>> = const { RefCell::new(Vec::new()) };
}

struct SessionGuard {
    previous_len: usize,
}

impl SessionGuard {
    fn push(sessions: impl IntoIterator<Item = Arc<Session>>) -> SessionGuard {
        SESSIONS.with(|current| {
            let mut current = current.borrow_mut();
            let previous_len = current.len();
            current.extend(sessions);
            ACTIVE_SESSIONS.fetch_add(current.len() - previous_len, Ordering::Relaxed);
            SessionGuard { previous_len }
        })
    }
}

impl Drop for SessionGuard {
    fn drop(&mut self) {
        SESSIONS.with(|current| {
            let mut current = current.borrow_mut();
            ACTIVE_SESSIONS.fetch_sub(current.len() - self.previous_len, Ordering::Relaxed);
            current.truncate(self.previous_len);
        });
    }
}

impl Testmark {
    pub const fn new(name: &'static str) -> Testmark {
        Testmark { name }
    }

    pub const fn name(&self) -> &'static str {
        self.name
    }

    pub fn hit(&self) {
        if ACTIVE_SESSIONS.load(Ordering::Relaxed) == 0 {
            return;
        }
        SESSIONS.with(|sessions| {
            for session in sessions.borrow().iter().filter(|it| it.name == self.name) {
                let mut hit_at = session.hit_at.lock();
                if hit_at.is_none() {
                    *hit_at = Some(Backtrace::force_capture());
                }
            }
        });
    }

    pub fn hit_on_false(&self, value: bool) -> bool {
        if !value {
            self.hit();
        }
        value
    }

    pub fn hit_on_true(&self, value: bool) -> bool {
        if value {
            self.hit();
        }
        value
    }

    fn check<T>(&self, expect_hit: bool, f: impl FnOnce() -> T) -> T {
        let already_checked =
            SESSIONS.with(|sessions| sessions.borrow().iter().any(|it| it.name == self.name));
        assert!(
            !already_checked,
            "Testmark `{}` is already being checked",
            self.name
        );
        let session = Arc::new(Session {
            name: self.name,
            hit_at: Mutex::new(None),
        });
        let result = {
            let _guard = SessionGuard::push([session.clone()]);
            f()
        };
        let hit_at = session.hit_at.lock();
        match (expect_hit, hit_at.as_ref()) {
            (true, None) => panic!("Testmark `{}` not hit", self.name),
            (false, Some(hit_at)) => panic!("Testmark `{}` hit at {hit_at};", self.name),
            _ => result,
        }
    }
}

/// A condition on testmarks checked around a test body.
pub trait TestmarkPred {
    fn check_hit<T>(&self, f: impl FnOnce() -> T) -> T;

    fn check_not_hit<T>(&self, f: impl FnOnce() -> T) -> T;
}

impl TestmarkPred for Testmark {
    fn check_hit<T>(&self, f: impl FnOnce() -> T) -> T {
        self.check(true, f)
    }

    fn check_not_hit<T>(&self, f: impl FnOnce() -> T) -> T {
        self.check(false, f)
    }
}

/// The inverse of a testmark: `(!MARK).check_hit(f)` checks that `MARK` is not hit.
#[derive(Debug, Clone, Copy)]
pub struct NotTestmark<'a>(&'a Testmark);

impl<'a> Not for &'a Testmark {
    type Output = NotTestmark<'a>;

    fn not(self) -> NotTestmark<'a> {
        NotTestmark(self)
    }
}

impl TestmarkPred for NotTestmark<'_> {
    fn check_hit<T>(&self, f: impl FnOnce() -> T) -> T {
        self.0.check_not_hit(f)
    }

    fn check_not_hit<T>(&self, f: impl FnOnce() -> T) -> T {
        self.0.check_hit(f)
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct EmptyTestmark;

impl TestmarkPred for EmptyTestmark {
    fn check_hit<T>(&self, f: impl FnOnce() -> T) -> T {
        f()
    }

    fn check_not_hit<T>(&self, f: impl FnOnce() -> T) -> T {
        f()
    }
}

/// The testmarks checked on the current thread, for hand-over to worker threads.
#[derive(Debug, Clone, Default)]
pub struct TestmarkScope(Vec<Arc<Session>>);

impl TestmarkScope {
    pub fn current() -> TestmarkScope {
        TestmarkScope(SESSIONS.with(|sessions| sessions.borrow().clone()))
    }

    /// Runs `f` recording hits into the sessions of this scope.
    pub fn run<R>(&self, f: impl FnOnce() -> R) -> R {
        let _guard = SessionGuard::push(self.0.iter().cloned());
        f()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::panic::{AssertUnwindSafe, catch_unwind};

    static FIRST: Testmark = Testmark::new("FIRST");
    static SECOND: Testmark = Testmark::new("SECOND");

    fn panic_message(result: std::thread::Result<()>) -> String {
        let payload = result.expect_err("expected the check to fail");
        match payload.downcast::<String>() {
            Ok(message) => *message,
            Err(payload) => payload
                .downcast_ref::<&str>()
                .map(|it| it.to_string())
                .unwrap_or_default(),
        }
    }

    #[test]
    fn hit_and_not_hit() {
        assert_eq!(
            FIRST.check_hit(|| {
                FIRST.hit();
                FIRST.hit();
                42
            }),
            42
        );
        FIRST.check_not_hit(|| SECOND.hit());
        (!&FIRST).check_hit(|| ());
        (!&FIRST).check_not_hit(|| FIRST.hit());
        EmptyTestmark.check_hit(|| ());
        assert!(!FIRST.hit_on_true(false));
        FIRST.check_hit(|| FIRST.hit_on_false(false));
    }

    #[test]
    fn failures() {
        let message = panic_message(catch_unwind(|| FIRST.check_hit(|| ())));
        assert_eq!(message, "Testmark `FIRST` not hit");

        let message = panic_message(catch_unwind(|| SECOND.check_not_hit(|| SECOND.hit())));
        assert!(
            message.starts_with("Testmark `SECOND` hit at "),
            "{message}"
        );

        let message = panic_message(catch_unwind(AssertUnwindSafe(|| {
            FIRST.check_hit(|| FIRST.check_hit(|| FIRST.hit()))
        })));
        assert_eq!(message, "Testmark `FIRST` is already being checked");
        FIRST.check_hit(|| FIRST.hit());
    }

    #[test]
    fn hits_on_worker_threads() {
        SECOND.check_hit(|| {
            let scope = TestmarkScope::current();
            std::thread::spawn(move || scope.run(|| SECOND.hit()))
                .join()
                .unwrap();
        });
        FIRST.check_not_hit(|| {
            std::thread::spawn(|| FIRST.hit()).join().unwrap();
        });
    }
}
