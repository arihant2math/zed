//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/extractStructFields/ui.kt

use rover_base::bundle::RsBundle;
use rover_syntax::names_validator::is_valid_rust_variable_identifier;

pub use crate::framework::refactoring::ExtractFieldsUi;
use crate::framework::refactoring::ExtractStructFieldsData;

/// Asks the user for the name of the struct the fields are extracted into.
pub fn show_extract_struct_fields_dialog(
    ui: &mut (impl ExtractFieldsUi + ?Sized),
) -> Option<String> {
    ui.select_struct_name(ExtractStructFieldsData::default())
}

/// The validation message for `name` as the name of the extracted struct, `None` if it is valid.
pub fn validate_struct_name(name: &str) -> Option<String> {
    if is_valid_rust_variable_identifier(name) {
        None
    } else {
        Some(RsBundle::message(
            "action.Rust.RsExtractStructFields.choose.name.dialog.invalid.name",
            &[],
        ))
    }
}
