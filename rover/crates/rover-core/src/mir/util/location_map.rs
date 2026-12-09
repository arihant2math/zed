//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/util/LocationMap.kt

use crate::mir::schemas::MirLocation;
use crate::mir::schemas::impls::MirBodyImpl;

#[derive(Debug, Clone)]
pub struct LocationMap<V> {
    inner: Vec<Vec<Option<V>>>,
}

impl<V> LocationMap<V> {
    pub fn new(body: &MirBodyImpl) -> Self {
        let inner = body
            .basic_blocks
            .iter()
            .map(|block| {
                let mut per_stmt = Vec::new();
                per_stmt.resize_with(block.statements().len() + 1, || None);
                per_stmt
            })
            .collect();
        Self { inner }
    }

    pub fn put(&mut self, key: &MirLocation, value: V) -> Option<V> {
        self.inner[key.block.index()][key.statement_index].replace(value)
    }

    pub fn get(&self, key: &MirLocation) -> Option<&V> {
        self.inner[key.block.index()][key.statement_index].as_ref()
    }

    pub fn get_mut(&mut self, key: &MirLocation) -> Option<&mut V> {
        self.inner[key.block.index()][key.statement_index].as_mut()
    }

    pub fn get_or_put_with(&mut self, key: &MirLocation, default: impl FnOnce() -> V) -> &mut V {
        self.inner[key.block.index()][key.statement_index].get_or_insert_with(default)
    }

    pub fn values(&self) -> impl Iterator<Item = &V> {
        self.inner.iter().flatten().flatten()
    }

    pub fn contains_key(&self, key: &MirLocation) -> bool {
        self.get(key).is_some()
    }
}
