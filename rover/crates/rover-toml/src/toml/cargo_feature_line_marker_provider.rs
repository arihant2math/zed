//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/CargoFeatureLineMarkerProvider.kt

use std::sync::Arc;

use rover_base::bundle::RsBundle;
use rover_base::experiments::RsExperiments;
use rover_base::icons::{RsIcon, RsIcons};
use rover_base::ids::FileId;
use rover_base::openapiext::is_feature_enabled;
use rover_base::text::TextRange;
use rover_cargo::cargo::CargoConstants;
use rover_cargo::project::model::{CargoProject, CargoProjectsService};
use rover_cargo::project::workspace::{FeatureState, Package, PackageFeature, PackageOrigin};
use rover_core::psi::ext::RsElementFileIdExt;
use rover_db::RoverDb;
use rover_ide::framework::{GutterIconAlignment, LineMarkerInfo};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use rover_syntax::toml_syntax::{
    TomlFile, TomlHeaderOwner, TomlKeySegment, TomlKeyValue, TomlSyntaxKind, TomlTable,
    TomlTableHeader,
};
use rustc_hash::FxHashSet;

use super::cargo_toml_psi_pattern::CargoTomlPsiPattern;
use super::util::{UtilTomlTableHeaderExt, toml_plugin_is_abi_compatible};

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
        let mut result = Vec::new();
        if !toml_plugin_is_abi_compatible() {
            return result;
        }

        let Some(first_element) = elements.first() else {
            return result;
        };
        let Some(file) = containing_toml_file(first_element) else {
            return result;
        };
        if !is_cargo_manifest(db, &file) {
            return result;
        }
        let Some(cargo_package) = file_id_of(&file).and_then(|id| id.find_cargo_package(db)) else {
            return result;
        };
        let features = cargo_package.feature_state();

        for element in elements {
            let Some(parent) = element.parent() else {
                continue;
            };
            if let Some(segment) = TomlKeySegment::cast(parent.clone()) {
                let is_feature_key = is_feature_key(&segment);
                if !is_feature_key && !is_dependency_name(db, &SyntaxElement::Node(parent.clone()))
                {
                    continue;
                }
                let Some(feature_name) = segment.name() else {
                    continue;
                };
                if !is_feature_key && !features.contains_key(&feature_name) {
                    continue;
                }
                result.push(Self::gen_feature_line_marker_info(
                    &segment,
                    &feature_name,
                    features.get(&feature_name).copied(),
                    &cargo_package,
                ));
            }
            if is_feature_enabled(RsExperiments::CARGO_FEATURES_SETTINGS_GUTTER)
                && element.kind() == TomlSyntaxKind::L_BRACKET.raw()
                && cargo_package.origin() == PackageOrigin::Workspace
            {
                let Some(header) = TomlTableHeader::cast(parent) else {
                    continue;
                };
                if !header.is_feature_list_header() {
                    continue;
                }
                result.push(Self::gen_settings_line_marker_info(&header));
            }
        }
        result
    }

    fn gen_feature_line_marker_info(
        element: &TomlKeySegment,
        name: &str,
        feature_state: Option<FeatureState>,
        cargo_package: &Package,
    ) -> CargoFeatureLineMarkerInfo {
        let range = anchor_range(element.syntax());

        match cargo_package.origin() {
            PackageOrigin::Workspace => {
                let icon = match feature_state {
                    Some(FeatureState::Enabled) => RsIcons::FEATURE_CHECKED_MARK,
                    Some(FeatureState::Disabled) | None => RsIcons::FEATURE_UNCHECKED_MARK,
                };
                CargoFeatureLineMarkerInfo {
                    info: line_marker_info(range, icon, format!("Toggle feature `{name}`")),
                    nav_handler: Some(CargoFeatureNavigationHandler::ToggleFeature),
                }
            }
            _ => {
                let icon = match feature_state {
                    Some(FeatureState::Enabled) => RsIcons::FEATURE_CHECKED_MARK_GRAYED,
                    Some(FeatureState::Disabled) | None => RsIcons::FEATURE_UNCHECKED_MARK_GRAYED,
                };
                let state = match feature_state {
                    Some(state) => format!("{state:?}"),
                    None => "null".to_owned(),
                };
                CargoFeatureLineMarkerInfo {
                    info: line_marker_info(range, icon, format!("Feature `{name}` is {state}")),
                    nav_handler: None,
                }
            }
        }
    }

    fn gen_settings_line_marker_info(header: &TomlTableHeader) -> CargoFeatureLineMarkerInfo {
        CargoFeatureLineMarkerInfo {
            info: line_marker_info(
                anchor_range(header.syntax()),
                RsIcons::FEATURES_SETTINGS,
                "Configure features".to_owned(),
            ),
            nav_handler: Some(CargoFeatureNavigationHandler::OpenSettings),
        }
    }
}

fn line_marker_info(range: TextRange, icon: RsIcon, tooltip: String) -> LineMarkerInfo {
    LineMarkerInfo {
        range,
        icon,
        tooltip: Some(tooltip),
        alignment: GutterIconAlignment::Right,
        targets: Vec::new(),
    }
}

/// The range of the first child of the node.
fn anchor_range(node: &SyntaxNode) -> TextRange {
    node.first_child_or_token()
        .map_or_else(|| node.text_range(), |anchor| anchor.text_range())
}

fn is_dependency_name(db: &RoverDb, element: &SyntaxElement) -> bool {
    CargoTomlPsiPattern::on_dependency_key().accepts(db, element)
        || CargoTomlPsiPattern::on_specific_dependency_header_key().accepts(db, element)
}

/// Whether the segment is the key of an entry of the `[features]` table.
fn is_feature_key(segment: &TomlKeySegment) -> bool {
    let Some(key_value) = segment
        .syntax()
        .parent()
        .and_then(|key| key.parent())
        .and_then(TomlKeyValue::cast)
    else {
        return false;
    };
    let Some(table) = key_value.syntax().parent().and_then(TomlTable::cast) else {
        return false;
    };
    table
        .header()
        .is_some_and(|header| header.is_feature_list_header())
}

/// Toggles the feature whose key contains the clicked element.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ToggleFeatureAction;

impl ToggleFeatureAction {
    pub fn navigate(&self, db: &RoverDb, element: &SyntaxElement) {
        let Some(context) = get_context(db, element) else {
            return;
        };
        let Some(feature_name) = strict_key_segment_ancestor(element).and_then(|it| it.name())
        else {
            return;
        };
        let old_state = context
            .cargo_package
            .feature_state()
            .get(&feature_name)
            .copied()
            .unwrap_or(FeatureState::Disabled);
        let new_state = !old_state;

        if let Some(file_id) = element.file_id()
            && db.vfs().has_overlay(file_id)
        {
            if let Err(error) = save_document(db, file_id) {
                tracing::warn!("cannot save `Cargo.toml` before toggling a feature: {error}");
                return;
            }
            context.cargo_projects_service.refresh_all_projects();
        }

        let features = FxHashSet::from_iter([PackageFeature::new(
            context.cargo_package.clone(),
            feature_name,
        )]);
        context.cargo_projects_service.modify_features(
            &context.cargo_project,
            &features,
            new_state,
        );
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
        match get_context(db, element) {
            Some(context) => Self::create_action_group_popup(&context),
            None => Vec::new(),
        }
    }

    fn create_action_group_popup(context: &Context) -> Vec<FeaturesSettingsCheckboxAction> {
        vec![
            FeaturesSettingsCheckboxAction::new(context.clone(), FeatureState::Enabled),
            FeaturesSettingsCheckboxAction::new(context.clone(), FeatureState::Disabled),
        ]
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
        let text = if new_state.is_enabled() {
            RsBundle::message("action.enable.text", &[])
        } else {
            RsBundle::message("disable", &[])
        };
        FeaturesSettingsCheckboxAction {
            description: RsBundle::message("action.all.features.description", &[&text]),
            text: RsBundle::message("action.all.features.text", &[&text]),
            context,
            new_state,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn description(&self) -> &str {
        &self.description
    }

    pub fn action_performed(&self) {
        let features = self.context.cargo_package.features().collect();
        self.context.cargo_projects_service.modify_features(
            &self.context.cargo_project,
            &features,
            self.new_state,
        );
    }
}

#[derive(Clone)]
struct Context {
    cargo_projects_service: Arc<dyn CargoProjectsService>,
    cargo_project: Arc<CargoProject>,
    cargo_package: Package,
}

fn get_context(db: &RoverDb, element: &SyntaxElement) -> Option<Context> {
    let file = containing_toml_file(element)?;
    if !is_cargo_manifest(db, &file) {
        return None;
    }

    let file_id = file_id_of(&file)?;
    let cargo_project = file_id.find_cargo_project(db)?;
    let cargo_package = file_id.find_cargo_package(db)?;
    Some(Context {
        cargo_projects_service: db.cargo_projects()?,
        cargo_project,
        cargo_package,
    })
}

fn containing_toml_file(element: &SyntaxElement) -> Option<TomlFile> {
    let node = match element {
        SyntaxElement::Node(node) => node.clone(),
        SyntaxElement::Token(token) => token.parent()?,
    };
    TomlFile::cast(node.root())
}

fn file_id_of(file: &TomlFile) -> Option<FileId> {
    file.syntax().file_id()
}

fn is_cargo_manifest(db: &RoverDb, file: &TomlFile) -> bool {
    file_id_of(file)
        .and_then(|file_id| db.file_path(file_id))
        .is_some_and(|path| {
            path.name()
                .eq_ignore_ascii_case(CargoConstants::MANIFEST_FILE)
        })
}

fn strict_key_segment_ancestor(element: &SyntaxElement) -> Option<TomlKeySegment> {
    let mut ancestors: Box<dyn Iterator<Item = SyntaxNode>> = match element {
        SyntaxElement::Node(node) => Box::new(node.ancestors().skip(1)),
        SyntaxElement::Token(token) => Box::new(token.parent_ancestors()),
    };
    ancestors.find_map(TomlKeySegment::cast)
}

/// Writes the unsaved content of the file to disk and drops the buffer.
fn save_document(db: &RoverDb, file_id: FileId) -> Result<(), String> {
    let vfs = db.vfs();
    let path = vfs.path(file_id).ok_or("unknown file")?;
    let text = vfs.read_text(file_id).map_err(|e| e.to_string())?;
    vfs.write_file(&path, text).map_err(|e| e.to_string())?;
    vfs.remove_overlay(&path);
    Ok(())
}
