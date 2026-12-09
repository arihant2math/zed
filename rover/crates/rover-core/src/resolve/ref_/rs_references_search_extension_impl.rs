//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve/ref/RsReferencesSearchExtensionImpl.kt

use bitflags::bitflags;
use rover_db::{GlobalSearchScope, RoverDb};
use smol_str::SmolStr;

use crate::psi::element::AnyRsElement;

bitflags! {
    /// Where occurrences of a searched word are looked for, IntelliJ's `UsageSearchContext`.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub struct UsageSearchContext: u8 {
        const IN_CODE = 0x1;
        const IN_COMMENTS = 0x2;
        const IN_STRINGS = 0x4;
        const IN_FOREIGN_LANGUAGES = 0x8;
        const IN_PLAIN_TEXT = 0x10;
        const ANY = 0xFF;
    }
}

/// A request to check the occurrences of `word` for references to `search_target`, IntelliJ's
/// `SearchRequestCollector.searchWord`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WordSearchRequest {
    pub word: SmolStr,
    pub scope: GlobalSearchScope,
    pub search_context: UsageSearchContext,
    pub case_sensitive: bool,
    pub search_target: AnyRsElement,
}

/// Extends reference search with occurrences the name of the element doesn't cover: tuple
/// field indices (`foo.0`) for tuple fields, and the name of the owned directory for module
/// files.
#[derive(Debug, Clone, Copy)]
pub struct RsReferencesSearchExtensionImpl;

impl RsReferencesSearchExtensionImpl {
    /// The additional word searches for references to `element_to_search` in
    /// `effective_search_scope`.
    pub fn process_query(
        db: &RoverDb,
        element_to_search: &AnyRsElement,
        effective_search_scope: &GlobalSearchScope,
    ) -> Vec<WordSearchRequest> {
        todo!()
    }
}
