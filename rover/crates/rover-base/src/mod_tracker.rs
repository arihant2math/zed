use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// A snapshot of a monotonic modification count.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Revision(pub u64);

impl Revision {
    pub const ZERO: Revision = Revision(0);

    pub const fn next(self) -> Revision {
        Revision(self.0 + 1)
    }
}

impl fmt::Display for Revision {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "r{}", self.0)
    }
}

/// A source of a modification count that increases whenever the tracked state changes.
pub trait ModificationTracker {
    fn modification_count(&self) -> u64;

    fn revision(&self) -> Revision {
        Revision(self.modification_count())
    }
}

impl<T: ModificationTracker + ?Sized> ModificationTracker for Arc<T> {
    fn modification_count(&self) -> u64 {
        (**self).modification_count()
    }
}

impl<T: ModificationTracker + ?Sized> ModificationTracker for &T {
    fn modification_count(&self) -> u64 {
        (**self).modification_count()
    }
}

/// A thread-safe counter, the equivalent of IntelliJ's `SimpleModificationTracker`.
#[derive(Debug, Default)]
pub struct AtomicModificationCounter {
    count: AtomicU64,
}

impl AtomicModificationCounter {
    pub const fn new() -> AtomicModificationCounter {
        AtomicModificationCounter {
            count: AtomicU64::new(0),
        }
    }

    /// Bumps the counter and returns the new count.
    pub fn increment(&self) -> u64 {
        self.count.fetch_add(1, Ordering::AcqRel) + 1
    }

    pub fn get(&self) -> u64 {
        self.count.load(Ordering::Acquire)
    }
}

impl ModificationTracker for AtomicModificationCounter {
    fn modification_count(&self) -> u64 {
        self.get()
    }
}

/// A counter of its own that also changes whenever an additional tracker changes.
pub struct CompositeModificationTracker {
    own: AtomicModificationCounter,
    additional: Arc<dyn ModificationTracker + Send + Sync>,
}

impl CompositeModificationTracker {
    pub fn new(
        additional: Arc<dyn ModificationTracker + Send + Sync>,
    ) -> CompositeModificationTracker {
        CompositeModificationTracker {
            own: AtomicModificationCounter::new(),
            additional,
        }
    }

    pub fn increment(&self) -> u64 {
        self.own.increment();
        self.modification_count()
    }
}

impl ModificationTracker for CompositeModificationTracker {
    fn modification_count(&self) -> u64 {
        self.own.get() + self.additional.modification_count()
    }
}

impl fmt::Debug for CompositeModificationTracker {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CompositeModificationTracker")
            .field("modification_count", &self.modification_count())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn composite_tracks_both_counters() {
        let base = Arc::new(AtomicModificationCounter::new());
        let composite = CompositeModificationTracker::new(base.clone());
        assert_eq!(composite.modification_count(), 0);
        assert_eq!(base.increment(), 1);
        assert_eq!(composite.modification_count(), 1);
        assert_eq!(composite.increment(), 2);
        assert_eq!(base.revision(), Revision(1));
        assert_eq!(composite.revision(), Revision(1).next());
    }
}
