//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/WithIndex.kt

/// An entity identified by its position in the list it was allocated in.
pub trait WithIndex {
    fn index(&self) -> usize;
}

pub trait WithIndexMutableListExt<T> {
    /// Appends the value built by `constructor` from the next free index and returns it.
    fn allocate(&mut self, constructor: impl FnOnce(usize) -> T) -> &mut T;
}

impl<T: WithIndex> WithIndexMutableListExt<T> for Vec<T> {
    fn allocate(&mut self, constructor: impl FnOnce(usize) -> T) -> &mut T {
        let index = self.len();
        self.push(constructor(index));
        &mut self[index]
    }
}

pub trait WithIndexListExt<T> {
    fn get_by_key(&self, key: &impl WithIndex) -> &T;
}

impl<T> WithIndexListExt<T> for [T] {
    fn get_by_key(&self, key: &impl WithIndex) -> &T {
        &self[key.index()]
    }
}
