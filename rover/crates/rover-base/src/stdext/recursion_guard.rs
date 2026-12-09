use std::any::Any;
use std::cell::RefCell;

struct Frame {
    key: Box<dyn Any>,
    reentrancy_stamp: u64,
}

#[derive(Default)]
struct CalculationStack {
    frames: Vec<Frame>,
    /// Bumped whenever a recursion is prevented; restored when the frame that was active
    /// before the prevention completes.
    reentrancy_count: u64,
}

thread_local! {
    static STACK: RefCell<CalculationStack> = RefCell::default();
}

/// Pops the frame pushed by [`recursion_guard`], also when the computation unwinds.
struct FrameGuard;

impl Drop for FrameGuard {
    fn drop(&mut self) {
        STACK.with(|stack| {
            let mut stack = stack.borrow_mut();
            if let Some(frame) = stack.frames.pop() {
                stack.reentrancy_count = frame.reentrancy_stamp;
            }
        });
    }
}

/// Runs `compute` unless a computation with an equal `key` is already in progress on the
/// current thread, in which case `None` is returned. The equivalent of IntelliJ's
/// `RecursionManager.doPreventingRecursion`.
///
/// Keys of different types never compare equal, so a key type acts as a guard namespace.
pub fn recursion_guard<K, R>(key: K, compute: impl FnOnce() -> R) -> Option<R>
where
    K: PartialEq + 'static,
{
    let entered = STACK.with(|stack| {
        let mut stack = stack.borrow_mut();
        let is_reentrant = stack.frames.iter().any(|frame| {
            frame
                .key
                .downcast_ref::<K>()
                .is_some_and(|active| *active == key)
        });
        if is_reentrant {
            stack.reentrancy_count += 1;
            return false;
        }
        let reentrancy_stamp = stack.reentrancy_count;
        stack.frames.push(Frame {
            key: Box::new(key),
            reentrancy_stamp,
        });
        true
    });
    if !entered {
        tracing::debug!("endless recursion prevented");
        return None;
    }
    let _guard = FrameGuard;
    Some(compute())
}

/// A snapshot of the recursion state of the current thread, see [`mark_stack`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StackStamp {
    reentrancy_count: u64,
}

impl StackStamp {
    /// Whether no recursion was prevented since this stamp was taken, so that the result of a
    /// computation started after it does not depend on an incomplete outer computation and
    /// may be cached.
    pub fn may_cache_now(self) -> bool {
        STACK.with(|stack| stack.borrow().reentrancy_count == self.reentrancy_count)
    }
}

/// The equivalent of IntelliJ's `RecursionManager.markStack`.
pub fn mark_stack() -> StackStamp {
    STACK.with(|stack| StackStamp {
        reentrancy_count: stack.borrow().reentrancy_count,
    })
}

#[cfg(test)]
mod tests {
    use std::panic::{self, AssertUnwindSafe};

    use super::*;
    use crate::cancel::Cancelled;

    fn depth() -> usize {
        STACK.with(|stack| stack.borrow().frames.len())
    }

    #[test]
    fn prevents_recursion_on_equal_keys() {
        let result = recursion_guard(1, || {
            assert_eq!(recursion_guard(1, || unreachable!()), None::<()>);
            assert_eq!(recursion_guard(1u64, || "other type"), Some("other type"));
            recursion_guard(2, || recursion_guard(1, || ()).is_none())
        });
        assert_eq!(result, Some(Some(true)));
        assert_eq!(depth(), 0);
        assert_eq!(recursion_guard(1, || 5), Some(5));
    }

    #[test]
    fn stack_is_restored_after_unwind() {
        let result = Cancelled::catch(AssertUnwindSafe(|| {
            recursion_guard("outer", || {
                recursion_guard("inner", || Cancelled::throw());
            })
        }));
        assert_eq!(result, Err(Cancelled));
        assert_eq!(depth(), 0);
        assert!(mark_stack().may_cache_now());

        let panicked = panic::catch_unwind(|| recursion_guard("outer", || panic!("boom")));
        assert!(panicked.is_err());
        assert_eq!(depth(), 0);
        assert_eq!(recursion_guard("outer", || 1), Some(1));
    }

    #[test]
    fn prevention_forbids_caching_until_loop_start_completes() {
        recursion_guard("a", || {
            let stamp = mark_stack();
            recursion_guard("b", || {
                let inner_stamp = mark_stack();
                assert_eq!(recursion_guard("a", || ()), None);
                assert!(!inner_stamp.may_cache_now());
            });
            assert!(stamp.may_cache_now());
        });
        assert!(mark_stack().may_cache_now());
    }
}
