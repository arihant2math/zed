//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/extractFunction/ui.kt

use rover_core::presentation::type_rendering::TypeRenderingExt;
use rover_core::types::ty::Ty;
use rover_db::RoverDb;
use rover_syntax::names_validator::is_valid_rust_variable_identifier;
use rustc_hash::FxHashSet;

pub use crate::framework::refactoring::ExtractFunctionUi;
use crate::framework::refactoring::{
    ExtractFunctionData, ExtractFunctionInput, ExtractFunctionParameter, FunctionVisibility,
};

use super::rs_extract_function_config::{Parameter, RsExtractFunctionConfig};

/// Asks the user for the name, the visibility and the parameters of the extracted function and
/// stores the answer in `config`. Returns `false` if the user cancels or picks a name that is
/// not a valid identifier.
pub fn extract_function_dialog(
    db: &RoverDb,
    config: &mut RsExtractFunctionConfig,
    ui: &mut (impl ExtractFunctionUi + ?Sized),
) -> bool {
    let Some(input) = ui.extract_function(extract_function_data(db, config)) else {
        return false;
    };
    update_config(config, &input);
    is_valid_rust_variable_identifier(&config.name)
}

/// The dialog contents for `config`: no name yet, private visibility, every parameter and the
/// resulting signature.
pub fn extract_function_data(
    db: &RoverDb,
    config: &RsExtractFunctionConfig,
) -> ExtractFunctionData {
    let mut initial = config.clone();
    initial.name.clear();
    initial.visibility_level_public = false;
    ExtractFunctionData {
        suggested_name: String::new(),
        visibility: FunctionVisibility::Private,
        parameters: config
            .parameters
            .iter()
            .zip(0..)
            .map(|(parameter, id)| parameter_data(db, id, parameter))
            .collect(),
        signature_preview: initial.signature(db),
    }
}

/// Stores the choices of the user in `config`.
pub fn update_config(config: &mut RsExtractFunctionConfig, input: &ExtractFunctionInput) {
    config.name = input.name.clone();
    config.visibility_level_public = input.visibility == FunctionVisibility::Public;
    for choice in &input.parameters {
        let Some(parameter) = usize::try_from(choice.id)
            .ok()
            .and_then(|index| config.parameters.get_mut(index))
        else {
            tracing::error!(
                "extract function answered with an unknown parameter {}",
                choice.id
            );
            continue;
        };
        parameter.is_selected = choice.selected;
        parameter.is_mutable = choice.is_mutable;
        if is_valid_rust_variable_identifier(&choice.name) {
            parameter.name = choice.name.clone();
        }
    }
}

fn parameter_data(db: &RoverDb, id: u32, parameter: &Parameter) -> ExtractFunctionParameter {
    ExtractFunctionParameter {
        id,
        name: parameter.name.clone(),
        ty: parameter.type_.as_ref().map(|ty| render_type(db, ty)),
        selected: parameter.is_selected,
        is_mutable: parameter.is_mutable,
    }
}

fn render_type(db: &RoverDb, ty: &Ty) -> String {
    ty.render(
        db,
        None,
        usize::MAX,
        "<unknown>",
        "<anonymous>",
        "'<unknown>",
        "<unknown>",
        "{integer}",
        "{float}",
        &FxHashSet::default(),
        true,
        false,
        false,
        false,
    )
}
