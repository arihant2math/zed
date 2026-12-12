//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/util/IndexAlloc.kt

use std::marker::PhantomData;

use crate::mir::with_index::WithIndex;

#[derive(Debug, Clone)]
pub struct IndexAlloc<T: WithIndex> {
    counter: usize,
    _marker: PhantomData<fn() -> T>,
}

impl<T: WithIndex> IndexAlloc<T> {
    pub fn new() -> Self {
        Self {
            counter: 0,
            _marker: PhantomData,
        }
    }

    pub fn size(&self) -> usize {
        self.counter
    }

    pub fn allocate(&mut self, constructor: impl FnOnce(usize) -> T) -> T {
        let index = self.counter;
        self.counter += 1;
        constructor(index)
    }
}

impl<T: WithIndex> Default for IndexAlloc<T> {
    fn default() -> Self {
        Self::new()
    }
}
