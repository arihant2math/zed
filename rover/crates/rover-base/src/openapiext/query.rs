//! Ported from intellij-rust: src/main/kotlin/org/rust/openapiext/Query.kt

use std::iter::{Filter, Map};

/// IntelliJ's lazily evaluated search `Query` is an iterator in Rover. These adapters keep the
/// lazy semantics explicit at call sites ported from Kotlin, where `Iterable` operations would
/// collect eagerly.
pub trait QueryExt: Iterator + Sized {
    fn filter_query<P>(self, condition: P) -> Filter<Self, P>
    where
        P: FnMut(&Self::Item) -> bool,
    {
        self.filter(condition)
    }

    /// Keeps the items convertible to `V`, e.g. a specific PSI node type out of a polymorphic
    /// element enum.
    fn filter_is_instance_query<V>(self) -> impl Iterator<Item = V>
    where
        V: TryFrom<Self::Item>,
    {
        self.filter_map(|item| V::try_from(item).ok())
    }

    fn map_query<V, F>(self, f: F) -> Map<Self, F>
    where
        F: FnMut(Self::Item) -> V,
    {
        self.map(f)
    }
}

impl<I: Iterator> QueryExt for I {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_adapters() {
        let values = [-2i64, 300, 7, -1000];
        let small: Vec<u8> = values.iter().copied().filter_is_instance_query().collect();
        assert_eq!(small, [7]);
        let doubled: Vec<i64> = values
            .iter()
            .filter_query(|it| **it > 0)
            .map_query(|it| it * 2)
            .collect();
        assert_eq!(doubled, [600, 14]);
    }
}
