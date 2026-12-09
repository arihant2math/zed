use std::any::{Any, TypeId};
use std::fmt;
use std::marker::PhantomData;
use std::sync::Arc;

use parking_lot::RwLock;
use rustc_hash::FxHashMap;

/// A typed key into a [`UserDataMap`], the equivalent of IntelliJ's `Key<T>`.
///
/// Keys are identified by their value type together with their name, so two keys only alias
/// when both match.
pub struct Key<T> {
    name: &'static str,
    _marker: PhantomData<fn() -> T>,
}

impl<T: Send + Sync + 'static> Key<T> {
    pub const fn new(name: &'static str) -> Key<T> {
        Key {
            name,
            _marker: PhantomData,
        }
    }

    pub const fn name(&self) -> &'static str {
        self.name
    }

    fn slot(&self) -> Slot {
        Slot {
            type_id: TypeId::of::<T>(),
            name: self.name,
        }
    }
}

impl<T> Clone for Key<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Key<T> {}

impl<T> fmt::Debug for Key<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Key({})", self.name)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Slot {
    type_id: TypeId,
    name: &'static str,
}

type Value = Arc<dyn Any + Send + Sync>;

/// A thread-safe heterogeneous map of user data, replacing IntelliJ's `UserDataHolderEx`.
#[derive(Default)]
pub struct UserDataMap {
    map: RwLock<FxHashMap<Slot, Value>>,
}

impl UserDataMap {
    pub fn new() -> UserDataMap {
        UserDataMap::default()
    }

    pub fn get<T: Send + Sync + 'static>(&self, key: &Key<T>) -> Option<Arc<T>> {
        let value = self.map.read().get(&key.slot())?.clone();
        downcast(value)
    }

    pub fn contains<T: Send + Sync + 'static>(&self, key: &Key<T>) -> bool {
        self.map.read().contains_key(&key.slot())
    }

    /// Stores `value`, returning the previous one.
    pub fn put<T: Send + Sync + 'static>(&self, key: &Key<T>, value: T) -> Option<Arc<T>> {
        self.put_arc(key, Arc::new(value))
    }

    pub fn put_arc<T: Send + Sync + 'static>(&self, key: &Key<T>, value: Arc<T>) -> Option<Arc<T>> {
        let previous = self.map.write().insert(key.slot(), value)?;
        downcast(previous)
    }

    pub fn remove<T: Send + Sync + 'static>(&self, key: &Key<T>) -> Option<Arc<T>> {
        let previous = self.map.write().remove(&key.slot())?;
        downcast(previous)
    }

    /// Returns the stored value, computing and storing it first if absent.
    ///
    /// `init` runs without holding the lock, so it may access this map. If another thread
    /// stores a value concurrently, that value wins and is returned (IntelliJ's
    /// `putUserDataIfAbsent`).
    pub fn get_or_insert_with<T: Send + Sync + 'static>(
        &self,
        key: &Key<T>,
        init: impl FnOnce() -> T,
    ) -> Arc<T> {
        if let Some(value) = self.get(key) {
            return value;
        }
        let value: Value = Arc::new(init());
        let stored = self.map.write().entry(key.slot()).or_insert(value).clone();
        downcast(stored).expect("user data slot is keyed by the value's TypeId")
    }

    pub fn clear(&self) {
        self.map.write().clear();
    }
}

fn downcast<T: Send + Sync + 'static>(value: Value) -> Option<Arc<T>> {
    value.downcast::<T>().ok()
}

impl fmt::Debug for UserDataMap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let map = self.map.read();
        let mut names: Vec<&str> = map.keys().map(|slot| slot.name).collect();
        names.sort_unstable();
        f.debug_struct("UserDataMap").field("keys", &names).finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    static COUNT: Key<u32> = Key::new("COUNT");
    static OTHER_COUNT: Key<u32> = Key::new("OTHER_COUNT");
    static NAME: Key<String> = Key::new("COUNT");

    #[test]
    fn put_get_remove() {
        let data = UserDataMap::new();
        assert_eq!(data.get(&COUNT), None);
        assert_eq!(data.put(&COUNT, 1), None);
        assert_eq!(data.put(&COUNT, 2).as_deref(), Some(&1));
        assert_eq!(data.get(&COUNT).as_deref(), Some(&2));
        assert_eq!(data.get(&OTHER_COUNT), None);
        assert_eq!(data.get(&NAME), None);

        data.put(&NAME, "rover".to_owned());
        assert_eq!(
            data.get(&NAME).as_deref().map(String::as_str),
            Some("rover")
        );
        assert_eq!(data.get(&COUNT).as_deref(), Some(&2));

        assert_eq!(data.remove(&COUNT).as_deref(), Some(&2));
        assert!(!data.contains(&COUNT));
        assert!(data.contains(&NAME));
    }

    #[test]
    fn get_or_insert_with_keeps_existing_value() {
        let data = UserDataMap::new();
        assert_eq!(*data.get_or_insert_with(&COUNT, || 7), 7);
        assert_eq!(*data.get_or_insert_with(&COUNT, || unreachable!()), 7);

        let reentrant = data.get_or_insert_with(&OTHER_COUNT, || *data.get(&COUNT).unwrap() + 1);
        assert_eq!(*reentrant, 8);
    }
}
