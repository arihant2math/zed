//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/extractFunction/ui.kt

use rover_db::RoverDb;

pub use crate::framework::refactoring::ExtractFunctionUi;
use crate::framework::refactoring::{ExtractFunctionData, ExtractFunctionInput};

use super::rs_extract_function_config::RsExtractFunctionConfig;

/// Asks the user for the name, the visibility and the parameters of the extracted function and
/// stores the answer in `config`. Returns `false` if the user cancels or picks a name that is
/// not a valid identifier.
pub fn extract_function_dialog(
    db: &RoverDb,
    config: &mut RsExtractFunctionConfig,
    ui: &mut (impl ExtractFunctionUi + ?Sized),
) -> bool {
    todo!()
}

/// The dialog contents for `config`: no name yet, private visibility, every parameter and the
/// resulting signature.
pub fn extract_function_data(
    db: &RoverDb,
    config: &RsExtractFunctionConfig,
) -> ExtractFunctionData {
    todo!()
}

/// Stores the choices of the user in `config`.
pub fn update_config(config: &mut RsExtractFunctionConfig, input: &ExtractFunctionInput) {
    todo!()
}
