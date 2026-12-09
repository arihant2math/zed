//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve/ref/RsReferencesSearchExtensionImpl.kt

use bitflags::bitflags;
use rover_db::{GlobalSearchScope, RoverDb};
use rover_syntax::generated::nodes::{RsTupleFieldDecl, RsTupleFields};
use smol_str::SmolStr;

use crate::psi::element::{AnyRsElement, PsiNode};
use crate::psi::ext::RsMod;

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
        match element_to_search {
            AnyRsElement::TupleFieldDecl(field) => {
                let Some(index) = tuple_field_index(db, field) else {
                    return Vec::new();
                };
                vec![WordSearchRequest {
                    word: SmolStr::new(index.to_string()),
                    scope: effective_search_scope.clone(),
                    search_context: UsageSearchContext::IN_CODE,
                    case_sensitive: false,
                    search_target: element_to_search.clone(),
                }]
            }
            AnyRsElement::File(file) => {
                let Some(directory) = file.get_owned_directory(db, false) else {
                    return Vec::new();
                };
                vec![WordSearchRequest {
                    word: SmolStr::new(directory.name()),
                    scope: effective_search_scope.clone(),
                    search_context: UsageSearchContext::IN_CODE
                        | UsageSearchContext::IN_FOREIGN_LANGUAGES
                        | UsageSearchContext::IN_COMMENTS
                        | UsageSearchContext::IN_STRINGS,
                    case_sensitive: true,
                    search_target: element_to_search.clone(),
                }]
            }
            _ => Vec::new(),
        }
    }
}

fn tuple_field_index(db: &RoverDb, field: &PsiNode<RsTupleFieldDecl>) -> Option<usize> {
    field
        .parent(db)?
        .cast::<RsTupleFields>()?
        .tuple_field_decl_list(db)
        .iter()
        .position(|it| it == field)
}
