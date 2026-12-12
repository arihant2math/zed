//! Cargo workspace, features, linter and toolchain.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CargoProjectStatusKind {
    UpToDate,
    NeedsUpdate,
    UpdateFailed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoProjectStatus {
    pub kind: CargoProjectStatusKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CargoTargetKind {
    Bin,
    Lib,
    Test,
    Bench,
    ExampleBin,
    ExampleLib,
    CustomBuild,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoTarget {
    pub name: String,
    pub kind: CargoTargetKind,
    pub crate_root: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launch_command: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FeatureState {
    Enabled,
    Disabled,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoFeature {
    pub name: String,
    pub state: FeatureState,
    #[serde(default)]
    pub deps: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoPackage {
    pub id: String,
    pub name: String,
    pub manifest_path: String,
    #[serde(default)]
    pub targets: Vec<CargoTarget>,
    #[serde(default)]
    pub features: Vec<CargoFeature>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoProject {
    pub manifest_path: String,
    pub presentable_name: String,
    pub status: CargoProjectStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root_package: Option<CargoPackage>,
    #[serde(default)]
    pub workspace_members: Vec<CargoPackage>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoWorkspaceResult {
    #[serde(default)]
    pub projects: Vec<CargoProject>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoRefreshParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manifest_path: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoRefreshResult {
    pub started: bool,
}

/// Parameters shared by `rover/cargo/attach` and `rover/cargo/detach`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoManifestParams {
    pub manifest_path: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoAttachResult {
    pub attached: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoDetachResult {
    pub detached: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoModifyFeaturesParams {
    pub manifest_path: String,
    pub package_id: String,
    pub features: Vec<String>,
    pub state: FeatureState,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoModifyFeaturesResult {
    pub applied: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CargoRunTargetParams {
    pub manifest_path: String,
    pub package_name: String,
    pub target_name: String,
    pub target_kind: CargoTargetKind,
}

/// The argument of [`TOGGLE_CARGO_FEATURE_COMMAND`](super::TOGGLE_CARGO_FEATURE_COMMAND).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToggleCargoFeatureArgs {
    pub manifest_path: String,
    pub package_id: String,
    pub feature: String,
}

/// The argument of [`CONFIGURE_CARGO_FEATURES_COMMAND`](super::CONFIGURE_CARGO_FEATURES_COMMAND).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigureCargoFeaturesArgs {
    pub manifest_path: String,
    pub package_id: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LinterTool {
    CargoCheck,
    Clippy,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinterStatusResult {
    pub tool: LinterTool,
    pub run_on_the_fly: bool,
    pub in_progress: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_duration_ms: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigureLinterParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<LinterTool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_on_the_fly: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigureLinterResult {
    pub tool: LinterTool,
    pub run_on_the_fly: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigureToolchainParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub toolchain_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub explicit_path_to_stdlib: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigureToolchainResult {
    pub valid: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}
