//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/project/toolwindow/CargoProjectTreeStructure.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/notifications/NoCargoProjectNotificationProvider.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/notifications/MissingToolchainNotificationProvider.kt
//!
//! The Cargo projects as the client sees them: the Cargo panel, feature toggles, banners and
//! the toolchain.

use std::sync::Arc;

use camino::{Utf8Path, Utf8PathBuf};
use rover_base::icons::RsIcons;
use rover_base::ids::FileId;
use rover_base::vfs::VfsPath;
use rover_cargo::project::model::{CargoProject, CargoProjectsService, UpdateStatus};
use rover_cargo::project::settings::RustProjectSettingsService;
use rover_cargo::project::workspace::{
    FeatureSource as CargoFeatureSource, FeatureState as CargoFeatureState, Package,
    PackageFeature, PackageOrigin, StandardLibrary, Target, TargetKind,
};
use rover_cargo::toolchain::tools::RustupExt;
use rover_cargo::toolchain::{CargoCommandLine, get_toolchain};
use rover_core::psi::ext::RsElementFileIdExt;
use rover_db::RoverDb;
use rover_ide::line_markers::GutterIconNavigationHandler;
use rover_ide::runconfig::profile::{cargo_profiles, with_profile};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::red::SyntaxElement;
use rover_syntax::toml_syntax::{TomlKeySegment, TomlTableHeader};
use rover_toml::toml::{
    CargoCrateDocLineMarkerProvider, CargoFeatureLineMarkerProvider, CargoFeatureNavigationHandler,
    UtilTomlTableHeaderExt,
};
use rustc_hash::FxHashSet;

use crate::convert;
use crate::handlers::console::{ConsoleLaunch, ConsoleLaunchError};
use crate::handlers::{CargoLens, CargoLensKind};
use crate::protocol::{
    Banner, BannerKind, CargoAttachCandidate, CargoFeatureInfo, CargoPackageInfo, CargoProfileInfo,
    CargoProjectInfo, CargoProjectStatus, CargoProjectStatusKind, CargoRunTargetParams,
    CargoRunnableArgs, CargoTargetInfo, CargoTargetKind, CargoWorkspaceResult, FeatureSource,
    FeatureState, Runnable, RunnableArgs, ToggleCargoFeatureArgs,
};

fn target_kind(kind: &TargetKind) -> Option<CargoTargetKind> {
    Some(match kind {
        TargetKind::Lib(_) => CargoTargetKind::Lib,
        TargetKind::Bin => CargoTargetKind::Bin,
        TargetKind::Test => CargoTargetKind::Test,
        TargetKind::ExampleBin => CargoTargetKind::ExampleBin,
        TargetKind::ExampleLib(_) => CargoTargetKind::ExampleLib,
        TargetKind::Bench => CargoTargetKind::Bench,
        TargetKind::CustomBuild => CargoTargetKind::CustomBuild,
        TargetKind::Unknown => return None,
    })
}

/// The Cargo command running a target from the Cargo panel.
pub fn launch_command(kind: CargoTargetKind) -> &'static str {
    match kind {
        CargoTargetKind::Bin | CargoTargetKind::ExampleBin => "run",
        CargoTargetKind::Lib | CargoTargetKind::ExampleLib | CargoTargetKind::CustomBuild => {
            "build"
        }
        CargoTargetKind::Test => "test",
        CargoTargetKind::Bench => "bench",
    }
}

fn feature_state(state: CargoFeatureState) -> FeatureState {
    match state {
        CargoFeatureState::Enabled => FeatureState::Enabled,
        CargoFeatureState::Disabled => FeatureState::Disabled,
    }
}

fn feature_source(source: CargoFeatureSource) -> FeatureSource {
    match source {
        CargoFeatureSource::User => FeatureSource::User,
        CargoFeatureSource::Default => FeatureSource::Default,
        CargoFeatureSource::Dependency => FeatureSource::Dependency,
        CargoFeatureSource::Implied => FeatureSource::Implied,
    }
}

fn package_info(package: &Package) -> CargoPackageInfo {
    let mut targets: Vec<CargoTargetInfo> = package
        .targets()
        .filter_map(|target| {
            let kind = target_kind(target.kind())?;
            Some(CargoTargetInfo {
                name: target.name().to_owned(),
                kind,
                crate_root: target.crate_root().as_str().to_owned(),
                launch_command: Some(launch_command(kind).to_owned()),
            })
        })
        .collect();
    targets.sort_by(|a, b| a.name.cmp(&b.name));
    let states = package.feature_state();
    let features = package
        .raw_features()
        .iter()
        .map(|(name, deps)| CargoFeatureInfo {
            name: name.clone(),
            state: feature_state(
                states
                    .get(name)
                    .copied()
                    .unwrap_or(CargoFeatureState::Disabled),
            ),
            deps: deps.clone(),
            source: package.feature_source(name).map(feature_source),
        })
        .collect();
    CargoPackageInfo {
        id: package.id().to_owned(),
        name: package.name().to_owned(),
        manifest_path: package.root_directory().join("Cargo.toml").into_string(),
        targets,
        features,
    }
}

fn project_info(project: &CargoProject) -> CargoProjectInfo {
    let status = match project.merged_status() {
        UpdateStatus::UpToDate => CargoProjectStatus {
            kind: CargoProjectStatusKind::UpToDate,
            reason: None,
        },
        UpdateStatus::NeedsUpdate => CargoProjectStatus {
            kind: CargoProjectStatusKind::NeedsUpdate,
            reason: None,
        },
        UpdateStatus::UpdateFailed(reason) => CargoProjectStatus {
            kind: CargoProjectStatusKind::UpdateFailed,
            reason: Some(reason),
        },
    };
    let mut packages: Vec<Package> = project
        .workspace()
        .map(|workspace| {
            workspace
                .packages()
                .filter(|package| package.origin() == PackageOrigin::Workspace)
                .collect()
        })
        .unwrap_or_default();
    packages.sort_by(|a, b| a.name().cmp(b.name()));
    let (root, members): (Vec<Package>, Vec<Package>) = packages
        .into_iter()
        .partition(|package| package.root_directory() == project.working_directory());
    CargoProjectInfo {
        manifest_path: project.manifest().to_string(),
        presentable_name: project.presentable_name().to_owned(),
        status,
        root_package: root.first().map(package_info),
        workspace_members: members.iter().map(package_info).collect(),
    }
}

/// The Cargo projects, sorted by name, with their status and workspace packages.
pub fn workspace(db: &RoverDb) -> CargoWorkspaceResult {
    let Some(service) = db.cargo_projects() else {
        return CargoWorkspaceResult::default();
    };
    let mut projects: Vec<CargoProjectInfo> = service
        .all_projects()
        .iter()
        .map(|project| project_info(project))
        .collect();
    projects.sort_by(|a, b| a.presentable_name.cmp(&b.presentable_name));
    CargoWorkspaceResult { projects }
}

fn find_project(
    service: &dyn CargoProjectsService,
    manifest_path: &str,
) -> Option<Arc<CargoProject>> {
    let manifest = Utf8Path::new(manifest_path);
    service
        .all_projects()
        .into_iter()
        .find(|project| project.manifest() == manifest)
}

pub fn attach(db: &RoverDb, manifest_path: &str) -> Result<(), String> {
    let service = db
        .cargo_projects()
        .ok_or("The Cargo projects are not loaded yet")?;
    let manifest = Utf8Path::new(manifest_path);
    if manifest.file_name() != Some("Cargo.toml") || !manifest.is_file() {
        return Err(format!("`{manifest_path}` is not a Cargo.toml file"));
    }
    if find_project(&*service, manifest_path).is_some() {
        return Err("This Cargo.toml is already attached".to_owned());
    }
    if service.attach_cargo_project(manifest) {
        Ok(())
    } else {
        Err("This Cargo.toml belongs to an attached Cargo project".to_owned())
    }
}

pub fn detach(db: &RoverDb, manifest_path: &str) -> bool {
    let Some(service) = db.cargo_projects() else {
        return false;
    };
    let Some(project) = find_project(&*service, manifest_path) else {
        return false;
    };
    service.detach_cargo_project(&project);
    true
}

pub fn modify_features(
    db: &RoverDb,
    manifest_path: &str,
    package_id: &str,
    features: &[String],
    state: FeatureState,
) -> bool {
    let Some(service) = db.cargo_projects() else {
        return false;
    };
    let Some(project) = find_project(&*service, manifest_path) else {
        return false;
    };
    let Some(package) = project
        .workspace()
        .and_then(|workspace| workspace.find_package_by_id(package_id))
    else {
        return false;
    };
    let features: FxHashSet<PackageFeature> = if features.is_empty() {
        package.features().collect()
    } else {
        features
            .iter()
            .map(|name| PackageFeature::new(package.clone(), name.clone()))
            .collect()
    };
    let state = match state {
        FeatureState::Enabled => CargoFeatureState::Enabled,
        FeatureState::Disabled => CargoFeatureState::Disabled,
    };
    service.modify_features(&project, &features, state);
    true
}

/// Forgets the features the user enabled or disabled in the package `package_id`, or in all
/// packages of the project, the "Reset to Default Features" action of the Cargo panel.
pub fn reset_features(db: &RoverDb, manifest_path: &str, package_id: Option<&str>) -> bool {
    let Some(service) = db.cargo_projects() else {
        return false;
    };
    let Some(project) = find_project(&*service, manifest_path) else {
        return false;
    };
    let packages = match package_id {
        Some(package_id) => {
            let Some(package) = project
                .workspace()
                .and_then(|workspace| workspace.find_package_by_id(package_id))
            else {
                return false;
            };
            vec![package]
        }
        None => Vec::new(),
    };
    service.reset_features(&project, &packages);
    true
}

/// The manifests inside the attached projects that no project loads, e.g. crates excluded from
/// a workspace.
pub fn attach_candidates(db: &RoverDb) -> Vec<CargoAttachCandidate> {
    let Some(service) = db.cargo_projects() else {
        return Vec::new();
    };
    rover_cargo::project::model::attach_candidates(&service.all_projects())
        .into_iter()
        .map(|candidate| CargoAttachCandidate {
            manifest_path: candidate.manifest.into_string(),
            project_manifest_path: candidate.project_manifest.into_string(),
            excluded: candidate.excluded,
        })
        .collect()
}

/// Toggles a feature of a workspace package; `false` if there is no such package.
pub fn toggle_feature(db: &RoverDb, args: &ToggleCargoFeatureArgs) -> bool {
    let Some(service) = db.cargo_projects() else {
        return false;
    };
    let Some(project) = find_project(&*service, &args.manifest_path) else {
        return false;
    };
    let Some(package) = project
        .workspace()
        .and_then(|workspace| workspace.find_package_by_id(&args.package_id))
        .filter(|package| package.origin() == PackageOrigin::Workspace)
    else {
        return false;
    };
    let old_state = package
        .feature_state()
        .get(&args.feature)
        .copied()
        .unwrap_or(CargoFeatureState::Disabled);
    let features = FxHashSet::from_iter([PackageFeature::new(package, args.feature.clone())]);
    service.modify_features(&project, &features, !old_state);
    true
}

fn find_target(project: &CargoProject, params: &CargoRunTargetParams) -> Option<Target> {
    project
        .workspace()?
        .packages()
        .filter(|package| package.name() == params.package_name)
        .flat_map(|package| package.targets().collect::<Vec<_>>())
        .find(|target| {
            target.name() == params.target_name
                && target_kind(target.kind()) == Some(params.target_kind)
        })
}

/// The Cargo profiles of the workspace of the project with the manifest `manifest_path`.
pub fn profiles(db: &RoverDb, manifest_path: &str) -> Vec<CargoProfileInfo> {
    let Some(project) = db
        .cargo_projects()
        .and_then(|service| find_project(&*service, manifest_path))
    else {
        return Vec::new();
    };
    cargo_profiles(db, &project)
        .into_iter()
        .map(|profile| CargoProfileInfo {
            builtin: profile.is_builtin(),
            name: profile.name,
            inherits: profile.inherits,
        })
        .collect()
}

/// The runnable of a target of the Cargo panel, building with `profile` if given.
pub fn run_target(
    db: &RoverDb,
    params: &CargoRunTargetParams,
    profile: Option<&str>,
) -> Option<Runnable> {
    let service = db.cargo_projects()?;
    let project = find_project(&*service, &params.manifest_path)?;
    let target = find_target(&project, params)?;
    let command = launch_command(params.target_kind);
    let mut cargo_args = vec![
        command.to_owned(),
        "--package".to_owned(),
        target.pkg().name().to_owned(),
    ];
    match target.kind() {
        TargetKind::Bin => cargo_args.extend(["--bin".to_owned(), target.name().to_owned()]),
        TargetKind::Test => cargo_args.extend(["--test".to_owned(), target.name().to_owned()]),
        TargetKind::Bench => cargo_args.extend(["--bench".to_owned(), target.name().to_owned()]),
        TargetKind::ExampleBin | TargetKind::ExampleLib(_) => {
            cargo_args.extend(["--example".to_owned(), target.name().to_owned()]);
        }
        TargetKind::Lib(_) => cargo_args.push("--lib".to_owned()),
        TargetKind::CustomBuild | TargetKind::Unknown => {}
    }
    if let Some(profile) = profile {
        let command_line = CargoCommandLine::with_arguments(
            cargo_args.remove(0),
            project.working_directory(),
            cargo_args,
        );
        let command_line = with_profile(command_line, profile);
        cargo_args = std::iter::once(command_line.command)
            .chain(command_line.additional_arguments)
            .collect();
    }
    let workspace_root = project
        .workspace_root_dir()
        .and_then(|root| root.as_local().map(Utf8Path::to_owned));
    Some(Runnable {
        label: format!("{command} {}", target.name()),
        location: None,
        args: RunnableArgs::Cargo(CargoRunnableArgs {
            environment: Default::default(),
            cwd: project.working_directory().to_owned(),
            override_cargo: None,
            workspace_root,
            cargo_args,
            executable_args: Vec::new(),
        }),
    })
}

/// The feature toggles and documentation links of a Cargo manifest.
pub fn lenses(db: &RoverDb, file_id: FileId) -> Vec<CargoLens> {
    let is_manifest = db
        .file_path(file_id)
        .is_some_and(|path| path.name() == "Cargo.toml");
    if !is_manifest {
        return Vec::new();
    }
    let Some(file) = db.parse_toml_file(file_id) else {
        return Vec::new();
    };
    let Some(package) = file_id.find_cargo_package(db) else {
        return Vec::new();
    };
    let manifest_path = file_id
        .find_cargo_project(db)
        .map(|project| project.manifest().to_string())
        .unwrap_or_default();
    let root = file.syntax().clone();
    let elements: Vec<SyntaxElement> = root.descendants_with_tokens().collect();
    let lens = |range, kind| CargoLens {
        range,
        manifest_path: manifest_path.clone(),
        package_id: package.id().to_owned(),
        kind,
    };
    let mut lenses = Vec::new();
    for marker in CargoFeatureLineMarkerProvider.collect_slow_line_markers(db, &elements) {
        if marker.nav_handler == Some(CargoFeatureNavigationHandler::OpenSettings) {
            continue;
        }
        let name = root
            .token_at_offset(marker.info.range.start())
            .right_biased()
            .and_then(|token| token.parent_ancestors().find_map(TomlKeySegment::cast))
            .and_then(|segment| segment.name());
        let Some(name) = name else {
            continue;
        };
        let enabled = marker.info.icon == RsIcons::FEATURE_CHECKED_MARK
            || marker.info.icon == RsIcons::FEATURE_CHECKED_MARK_GRAYED;
        lenses.push(lens(
            marker.info.range,
            CargoLensKind::Feature {
                name,
                enabled,
                toggleable: marker.nav_handler
                    == Some(CargoFeatureNavigationHandler::ToggleFeature),
            },
        ));
    }
    if package.origin() == PackageOrigin::Workspace {
        for header in root.descendants().filter_map(TomlTableHeader::cast) {
            if header.is_feature_list_header() {
                let range = header
                    .syntax()
                    .first_child_or_token()
                    .map_or_else(|| header.syntax().text_range(), |it| it.text_range());
                lenses.push(lens(range, CargoLensKind::ConfigureFeatures));
            }
        }
    }
    for marker in CargoCrateDocLineMarkerProvider.collect_slow_line_markers(db, &elements) {
        if let Some(GutterIconNavigationHandler::OpenUrl(url)) = marker.nav_handler {
            lenses.push(lens(marker.info.range, CargoLensKind::Docs { url }));
        }
    }
    lenses.sort_by_key(|lens| lens.range.start());
    lenses
}

fn is_rust_or_manifest(path: &VfsPath) -> bool {
    path.name().ends_with(".rs") || path.name() == "Cargo.toml"
}

/// The banners of the open files: a missing toolchain or standard library, and files outside
/// every Cargo project.
pub fn banners(db: &RoverDb, open_files: &[FileId]) -> Vec<Banner> {
    let files: Vec<(FileId, VfsPath)> = open_files
        .iter()
        .filter_map(|&file_id| Some((file_id, db.file_path(file_id)?)))
        .filter(|(_, path)| path.is_local() && is_rust_or_manifest(path))
        .collect();
    let Some(service) = db.cargo_projects() else {
        return Vec::new();
    };
    let toolchain = db
        .try_service::<RustProjectSettingsService>()
        .and_then(|settings| settings.toolchain())
        .filter(|toolchain| toolchain.looks_like_valid_toolchain());
    let banner = |kind: BannerKind, uri: Option<lsp_types::Url>| Banner {
        kind,
        uri,
        message: kind.message().to_owned(),
    };
    let mut banners = Vec::new();
    if toolchain.is_none() {
        banners.push(banner(BannerKind::NoRustToolchain, None));
    }
    if !service.initialized() {
        return banners;
    }
    if !service.has_at_least_one_valid_project() {
        if !files.is_empty() {
            banners.push(banner(BannerKind::NoCargoProjects, None));
        }
        return banners;
    }
    let mut stdlib_missing = false;
    let projects = service.all_projects();
    for (_, path) in &files {
        let uri = convert::url(path).ok();
        let project = service.find_project_for_file(path);
        // A project that failed to load has no packages to find the file in.
        let failed_owner = project
            .is_none()
            .then(|| {
                let local = path.as_local()?;
                projects
                    .iter()
                    .filter(|project| local.starts_with(project.working_directory()))
                    .max_by_key(|project| project.working_directory().as_str().len())
                    .filter(|project| project.workspace().is_none())
            })
            .flatten();
        for owner in project
            .as_deref()
            .into_iter()
            .chain(failed_owner.map(|it| &**it))
        {
            if let UpdateStatus::UpdateFailed(reason) = owner.workspace_status() {
                banners.push(Banner {
                    kind: BannerKind::NoCargoProjects,
                    uri: uri.clone(),
                    message: format!(
                        "Cargo project `{}` failed to load: {reason}",
                        owner.presentable_name()
                    ),
                });
            }
            for warning in owner.sync_warnings() {
                banners.push(Banner {
                    kind: BannerKind::NoRustToolchain,
                    uri: uri.clone(),
                    message: warning.clone(),
                });
            }
        }
        match project {
            None => {
                let attachable = path.name() != "Cargo.toml"
                    || !projects
                        .iter()
                        .any(|project| path.as_local() == Some(project.manifest()));
                if attachable && failed_owner.is_none() {
                    banners.push(banner(BannerKind::FileNotInCargoProject, uri));
                }
            }
            Some(project) => {
                let has_stdlib = project
                    .workspace()
                    .is_none_or(|workspace| workspace.has_standard_library());
                let rustup = toolchain
                    .as_ref()
                    .is_some_and(|toolchain| toolchain.is_rustup_available());
                stdlib_missing |= !has_stdlib && !rustup;
            }
        }
    }
    if stdlib_missing && toolchain.is_some() {
        banners.push(banner(BannerKind::NoAttachedStdlib, None));
    }
    banners
}

/// Sets the toolchain and the sources of the standard library.
pub fn configure_toolchain(
    db: &RoverDb,
    toolchain_path: Option<&str>,
    explicit_path_to_stdlib: Option<&str>,
) -> Result<(), String> {
    let settings = db
        .try_service::<RustProjectSettingsService>()
        .ok_or("The project is not loaded yet")?;
    let toolchain = match toolchain_path.map(str::trim).filter(|it| !it.is_empty()) {
        Some(path) => Some(
            get_toolchain(Utf8Path::new(path))
                .filter(|toolchain| toolchain.looks_like_valid_toolchain())
                .ok_or_else(|| {
                    format!("Invalid toolchain location: can't find Cargo in `{path}`")
                })?,
        ),
        None => None,
    };
    let stdlib = match explicit_path_to_stdlib
        .map(str::trim)
        .filter(|it| !it.is_empty())
    {
        Some(path) => {
            StandardLibrary::find_src_dir(Utf8Path::new(path))
                .ok_or_else(|| format!("`{path}` is not a valid standard library source path"))?;
            Some(path.to_owned())
        }
        None => None,
    };
    settings.modify(|state| {
        if let Some(toolchain) = &toolchain {
            state.set_toolchain(Some(&**toolchain));
        }
        if stdlib.is_some() {
            state.explicit_path_to_stdlib = stdlib.clone();
        }
    });
    Ok(())
}

/// How to start `evcxr` for the console of the project with the manifest `manifest_path`.
pub fn console_launch(
    db: &RoverDb,
    manifest_path: Option<&str>,
) -> Result<ConsoleLaunch, ConsoleLaunchError> {
    let service = db
        .cargo_projects()
        .ok_or(ConsoleLaunchError::NoCargoProject)?;
    let project = match manifest_path {
        Some(manifest_path) => find_project(&*service, manifest_path),
        None => service.all_projects().into_iter().next(),
    }
    .ok_or(ConsoleLaunchError::NoCargoProject)?;
    let toolchain = db
        .try_service::<RustProjectSettingsService>()
        .and_then(|settings| settings.toolchain())
        .ok_or(ConsoleLaunchError::NoToolchain)?;
    if !toolchain.has_cargo_executable("evcxr") {
        return Err(ConsoleLaunchError::EvcxrNotInstalled);
    }
    Ok(ConsoleLaunch {
        program: toolchain.path_to_cargo_executable("evcxr"),
        working_directory: Utf8PathBuf::from(project.working_directory()),
    })
}
