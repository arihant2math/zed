pub mod cargo_dependency_crate_visitor;
pub use self::cargo_dependency_crate_visitor::*;
pub mod cargo_toml_cyclic_feature_inspection;
pub use self::cargo_toml_cyclic_feature_inspection::*;
pub mod cargo_toml_invalid_value_inspection;
pub use self::cargo_toml_invalid_value_inspection::*;
pub mod cargo_toml_redundant_package_inspection;
pub use self::cargo_toml_redundant_package_inspection::*;
pub mod cargo_toml_schema_inspection;
pub use self::cargo_toml_schema_inspection::*;
pub mod cargo_toml_workspace_inheritance_inspection;
pub use self::cargo_toml_workspace_inheritance_inspection::*;
pub mod cargo_toml_inspection_tool_base;
pub use self::cargo_toml_inspection_tool_base::*;
pub mod crate_not_found_inspection;
pub use self::crate_not_found_inspection::*;
pub mod crate_version_inspection;
pub use self::crate_version_inspection::*;
pub mod crate_version_invalid_inspection;
pub use self::crate_version_invalid_inspection::*;
pub mod missing_features_inspection;
pub use self::missing_features_inspection::*;
pub mod new_crate_version_available_inspection;
pub use self::new_crate_version_available_inspection::*;
pub mod toml_duplicated_key_inspection;
pub use self::toml_duplicated_key_inspection::*;
pub mod toml_invalid_keyword_segment_inspection;
pub use self::toml_invalid_keyword_segment_inspection::*;
pub mod toml_local_inspection_tool_base;
pub use self::toml_local_inspection_tool_base::*;
pub mod update_crate_version_fix;
pub use self::update_crate_version_fix::*;

use rover_ide::framework::annotator::LocalInspection;

/// All local inspections of `Cargo.toml` support, in the order of their registration in
/// `META-INF/rust-toml.xml`.
pub static ALL_INSPECTIONS: &[&dyn LocalInspection] = &[
    &MissingFeaturesInspection,
    &CargoTomlCyclicFeatureInspection,
    &CrateNotFoundInspection,
    &CrateVersionInvalidInspection,
    &NewCrateVersionAvailableInspection,
    &TomlInvalidKeywordSegmentInspection,
    &TomlDuplicatedKeyInspection,
    &CargoTomlInvalidValueInspection,
    &CargoTomlSchemaInspection,
    &CargoTomlWorkspaceInheritanceInspection,
    &CargoTomlRedundantPackageInspection,
];
