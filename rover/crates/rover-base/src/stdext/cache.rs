//! Ported from intellij-rust: src/main/kotlin/org/rust/stdext/Cache.kt

use std::hash::Hash;

use rustc_hash::FxHashMap;

#[derive(Debug, Clone)]
pub struct Cache<K, V> {
    map: FxHashMap<K, V>,
}

impl<K, V> Default for Cache<K, V> {
    fn default() -> Self {
        Cache {
            map: FxHashMap::default(),
        }
    }
}

impl<K: Eq + Hash, V> Cache<K, V> {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get_or_put(&mut self, key: K, default_value: impl FnOnce() -> V) -> &V {
        self.map.entry(key).or_insert_with(default_value)
    }
}
