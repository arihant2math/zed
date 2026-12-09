//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/navigation/goto/RsImplsSearch.kt

use rover_core::psi::element::AnyRsElement;
use rover_db::RoverDb;

/// The implementations of structs, enums, traits and associated items, the executor of
/// IntelliJ's `DefinitionsScopedSearch`.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsImplsSearch;

impl RsImplsSearch {
    /// Passes the implementations of `element` to `consumer` until it returns `false`.
    /// Elements that can't have implementations have none.
    pub fn process_query(
        &self,
        db: &RoverDb,
        element: &AnyRsElement,
        consumer: &mut dyn FnMut(AnyRsElement) -> bool,
    ) {
        todo!()
    }
}
