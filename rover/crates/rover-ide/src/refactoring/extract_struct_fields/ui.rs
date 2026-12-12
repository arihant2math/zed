//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/extractStructFields/ui.kt

pub use crate::framework::refactoring::ExtractFieldsUi;
use crate::framework::refactoring::ExtractStructFieldsData;

/// Asks the user for the name of the struct the fields are extracted into.
pub fn show_extract_struct_fields_dialog(
    ui: &mut (impl ExtractFieldsUi + ?Sized),
) -> Option<String> {
    ui.select_struct_name(ExtractStructFieldsData::default())
}
