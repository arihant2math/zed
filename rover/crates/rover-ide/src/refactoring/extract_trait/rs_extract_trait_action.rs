//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/extractTrait/RsExtractTraitAction.kt

use rover_base::constants::RsLanguage;

use crate::framework::refactoring::RefactoringKind;
use crate::refactoring::extract_trait::rs_extract_trait_handler::RsExtractTraitHandler;

pub struct RsExtractTraitAction;

impl RsExtractTraitAction {
    pub const KIND: RefactoringKind = RefactoringKind::ExtractTrait;

    pub fn is_available_for_language(&self, language: &str) -> bool {
        language == RsLanguage::ID
    }

    pub fn get_refactoring_handler(&self) -> RsExtractTraitHandler {
        RsExtractTraitHandler
    }
}
