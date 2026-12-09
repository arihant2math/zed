use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};

use dashmap::DashMap;
use dashmap::mapref::entry::Entry;
use rustc_hash::FxBuildHasher;
use smol_str::SmolStr;

macro_rules! newtype_id {
    ($(#[$attr:meta])* $name:ident($raw:ty)) => {
        $(#[$attr])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(pub $raw);

        impl $name {
            pub const fn raw(self) -> $raw {
                self.0
            }
        }

        impl From<$raw> for $name {
            fn from(raw: $raw) -> $name {
                $name(raw)
            }
        }

        impl From<$name> for $raw {
            fn from(id: $name) -> $raw {
                id.0
            }
        }
    };
}

newtype_id!(
    /// A file registered in the `Vfs`.
    FileId(u32)
);
newtype_id!(
    /// A crate in the crate graph, stable across crate graph rebuilds.
    CratePersistentId(u32)
);
newtype_id!(MacroCallId(u32));
newtype_id!(
    /// A node of a file's `StubTree` arena.
    StubId(u32)
);
newtype_id!(
    /// A node local to a single syntax tree or body.
    LocalNodeId(u32)
);
newtype_id!(
    /// A registered stub or file-based index.
    IndexId(u16)
);

/// Identifies a syntax tree. Physical files map to `[0, 2^32)` through [`TreeId::from_file`];
/// non-physical trees (macro expansions, code fragments, doctests, synthetic trees) get unique
/// ids from [`TreeId::next_ephemeral`] in `[2^32, 2^64)`.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TreeId(u64);

const FIRST_EPHEMERAL_TREE_ID: u64 = 1 << 32;

static NEXT_EPHEMERAL_TREE_ID: AtomicU64 = AtomicU64::new(FIRST_EPHEMERAL_TREE_ID);

impl TreeId {
    pub const fn from_file(file_id: FileId) -> TreeId {
        TreeId(file_id.0 as u64)
    }

    pub fn next_ephemeral() -> TreeId {
        TreeId(NEXT_EPHEMERAL_TREE_ID.fetch_add(1, Ordering::Relaxed))
    }

    pub const fn raw(self) -> u64 {
        self.0
    }

    pub const fn is_physical(self) -> bool {
        self.0 < FIRST_EPHEMERAL_TREE_ID
    }

    pub const fn file_id(self) -> Option<FileId> {
        if self.is_physical() {
            Some(FileId(self.0 as u32))
        } else {
            None
        }
    }
}

impl From<FileId> for TreeId {
    fn from(file_id: FileId) -> TreeId {
        TreeId::from_file(file_id)
    }
}

impl fmt::Debug for TreeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.file_id() {
            Some(file_id) => write!(f, "TreeId(file {})", file_id.0),
            None => write!(f, "TreeId(ephemeral {})", self.0 - FIRST_EPHEMERAL_TREE_ID),
        }
    }
}

/// A thread-safe string interner. Interned strings share their heap allocation, while short
/// strings stay inline in the returned `SmolStr`.
#[derive(Default)]
pub struct Interner {
    strings: DashMap<SmolStr, (), FxBuildHasher>,
}

impl Interner {
    pub fn new() -> Interner {
        Interner::default()
    }

    pub fn intern(&self, text: &str) -> SmolStr {
        if let Some(interned) = self.strings.get(text) {
            return interned.key().clone();
        }
        let interned = SmolStr::new(text);
        match self.strings.entry(interned.clone()) {
            Entry::Occupied(entry) => entry.key().clone(),
            Entry::Vacant(entry) => {
                entry.insert(());
                interned
            }
        }
    }

    pub fn len(&self) -> usize {
        self.strings.len()
    }

    pub fn is_empty(&self) -> bool {
        self.strings.is_empty()
    }
}

impl fmt::Debug for Interner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Interner")
            .field("len", &self.len())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tree_id_ranges() {
        let physical = TreeId::from_file(FileId(42));
        assert!(physical.is_physical());
        assert_eq!(physical.file_id(), Some(FileId(42)));
        assert_eq!(
            TreeId::from_file(FileId(u32::MAX)).file_id(),
            Some(FileId(u32::MAX))
        );

        let first = TreeId::next_ephemeral();
        let second = TreeId::next_ephemeral();
        assert!(!first.is_physical());
        assert_eq!(first.file_id(), None);
        assert!(first.raw() >= 1 << 32);
        assert!(second > first);
    }

    #[test]
    fn interner_shares_strings() {
        let interner = Interner::new();
        let long = "a_rather_long_identifier_that_does_not_fit_inline";
        let first = interner.intern(long);
        let second = interner.intern(long);
        assert_eq!(first, second);
        assert_eq!(first.as_str().as_ptr(), second.as_str().as_ptr());
        interner.intern("short");
        assert_eq!(interner.len(), 2);
    }
}
