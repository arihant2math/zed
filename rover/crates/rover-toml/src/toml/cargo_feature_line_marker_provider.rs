//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/CargoFeatureLineMarkerProvider.kt

use std::sync::Arc;

use rover_cargo::project::model::{CargoProject, CargoProjectsService};
use rover_cargo::project::workspace::{FeatureState, Package};
use rover_db::RoverDb;
use rover_ide::framework::LineMarkerInfo;
use rover_syntax::red::SyntaxElement;
use rover_syntax::toml_syntax::{TomlKeySegment, TomlTableHeader};

/// What clicking a Cargo feature gutter icon does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CargoFeatureNavigationHandler {
    /// Toggles the feature, see [`ToggleFeatureAction`].
    ToggleFeature,
    /// Offers to enable or disable all features, see [`OpenSettingsAction`].
    OpenSettings,
}

/// A gutter icon of a Cargo feature or of the `[features]` table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CargoFeatureLineMarkerInfo {
    pub info: LineMarkerInfo,
    pub nav_handler: Option<CargoFeatureNavigationHandler>,
}

/// Shows the state of the features of a package and of the optional dependencies used as
/// features in `Cargo.toml`, and toggles them for workspace packages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct CargoFeatureLineMarkerProvider;

impl CargoFeatureLineMarkerProvider {
    pub fn get_line_marker_info(
        &self,
        _db: &RoverDb,
        _element: &SyntaxElement,
    ) -> Option<CargoFeatureLineMarkerInfo> {
        None
    }

    pub fn collect_slow_line_markers(
        &self,
        db: &RoverDb,
        elements: &[SyntaxElement],
    ) -> Vec<CargoFeatureLineMarkerInfo> {
        todo!()
    }

    fn gen_feature_line_marker_info(
        element: &TomlKeySegment,
        name: &str,
        feature_state: Option<FeatureState>,
        cargo_package: &Package,
    ) -> CargoFeatureLineMarkerInfo {
        todo!()
    }

    fn gen_settings_line_marker_info(header: &TomlTableHeader) -> CargoFeatureLineMarkerInfo {
        todo!()
    }
}

fn is_dependency_name(db: &RoverDb, element: &SyntaxElement) -> bool {
    todo!()
}

/// Whether the segment is the key of an entry of the `[features]` table.
fn is_feature_key(segment: &TomlKeySegment) -> bool {
    todo!()
}

/// Toggles the feature whose key contains the clicked element.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ToggleFeatureAction;

impl ToggleFeatureAction {
    pub fn navigate(&self, db: &RoverDb, element: &SyntaxElement) {
        todo!()
    }
}

/// Offers to enable or disable all features of the package of the clicked `[features]` table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct OpenSettingsAction;

impl OpenSettingsAction {
    /// The actions to show in a popup.
    pub fn navigate(
        &self,
        db: &RoverDb,
        element: &SyntaxElement,
    ) -> Vec<FeaturesSettingsCheckboxAction> {
        todo!()
    }

    fn create_action_group_popup(context: &Context) -> Vec<FeaturesSettingsCheckboxAction> {
        todo!()
    }
}

/// Sets the state of all features of a package.
#[derive(Clone)]
pub struct FeaturesSettingsCheckboxAction {
    context: Context,
    new_state: FeatureState,
    text: String,
    description: String,
}

impl FeaturesSettingsCheckboxAction {
    fn new(context: Context, new_state: FeatureState) -> FeaturesSettingsCheckboxAction {
        todo!()
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn description(&self) -> &str {
        &self.description
    }

    pub fn action_performed(&self) {
        todo!()
    }
}

#[derive(Clone)]
struct Context {
    cargo_projects_service: Arc<dyn CargoProjectsService>,
    cargo_project: Arc<CargoProject>,
    cargo_package: Package,
}

fn get_context(db: &RoverDb, element: &SyntaxElement) -> Option<Context> {
    todo!()
}
