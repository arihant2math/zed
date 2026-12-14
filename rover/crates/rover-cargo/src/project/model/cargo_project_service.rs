//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/project/model/CargoProjectService.kt

use std::fmt;
use std::sync::{Arc, OnceLock};

use camino::{Utf8Path, Utf8PathBuf};
use rover_base::bundle::RsBundle;
use rover_base::notifications::{Notification, NotificationSeverity};
use rover_base::stdext::CompletableFuture;
use rover_base::user_data::UserDataMap;
use rover_base::vfs::{Vfs, VfsPath};
use rustc_hash::FxHashSet;

use crate::cargo::ProjectLayout;
use crate::project::workspace::{
    CargoWorkspace, FeatureState, Package, PackageFeature, PackageOrigin, StandardLibrary,
};
use crate::toolchain::impl_::RustcVersion;
use crate::toolchain::suggest;
use crate::toolchain::tools::RustupExt;

use super::impl_::{CargoProjectsServiceImpl, SyncEvent, UserDisabledFeatures};

pub type CargoProjectsFuture = CompletableFuture<Vec<Arc<CargoProject>>>;

/// Stores the list of [`CargoProject`]s of the current project.
pub trait CargoProjectsService: Send + Sync {
    fn all_projects(&self) -> Vec<Arc<CargoProject>>;

    fn has_at_least_one_valid_project(&self) -> bool;

    fn initialized(&self) -> bool;

    fn find_project_for_file(&self, file: &VfsPath) -> Option<Arc<CargoProject>>;

    fn find_package_for_file(&self, file: &VfsPath) -> Option<Package>;

    /// `manifest` is the path to the `Cargo.toml` file of the project that should be attached.
    fn attach_cargo_project(&self, manifest: &Utf8Path) -> bool;

    fn attach_cargo_projects(&self, manifests: &[Utf8PathBuf]);

    fn detach_cargo_project(&self, cargo_project: &CargoProject);

    fn refresh_all_projects(&self) -> CargoProjectsFuture;

    fn discover_and_refresh(&self) -> CargoProjectsFuture;

    fn suggest_manifests(&self) -> Vec<VfsPath>;

    fn modify_features(
        &self,
        cargo_project: &CargoProject,
        features: &FxHashSet<PackageFeature>,
        new_state: FeatureState,
    );

    /// Forgets the features the user enabled or disabled in `packages` (all packages of the
    /// project if empty), so that only the features enabled by default stay enabled.
    fn reset_features(&self, cargo_project: &CargoProject, packages: &[Package]);

    /// Registers callbacks for project model changes, the equivalent of subscribing to
    /// `CARGO_PROJECTS_TOPIC` and `CARGO_PROJECTS_REFRESH_TOPIC`.
    fn subscribe(&self, listener: Arc<dyn CargoEventListener>);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CargoRefreshStatus {
    Success,
    Failure,
    Cancel,
}

/// Callbacks through which the project model reaches the upper layers (PSI, macro expansion,
/// highlighting) without depending on them.
pub trait CargoEventListener: Send + Sync {
    /// The set of projects or their contents changed.
    fn cargo_projects_updated(
        &self,
        _service: &dyn CargoProjectsService,
        _projects: &[Arc<CargoProject>],
    ) {
    }

    fn on_refresh_started(&self) {}

    fn on_refresh_finished(&self, _status: CargoRefreshStatus) {}

    /// A progress event of a running Cargo sync.
    fn on_sync_event(&self, _event: &SyncEvent) {}

    /// Cached PSI-derived data must be dropped and highlighting restarted, e.g. after the user
    /// changed the features of a project.
    fn drop_psi_caches(&self) {}

    /// The Rust structure of the project changed without file changes, e.g. the edition of the
    /// test projects.
    fn inc_rust_structure_modification_count(&self) {}
}

pub trait CargoProjectServiceExt {
    fn is_generated_file(&self, file: &VfsPath) -> bool;
}

impl<T: CargoProjectsService + ?Sized> CargoProjectServiceExt for T {
    fn is_generated_file(&self, file: &VfsPath) -> bool {
        let Some(out_dir) = self
            .find_package_for_file(file)
            .and_then(|pkg| pkg.out_dir())
        else {
            return false;
        };
        file.starts_with(&out_dir)
    }
}

/// A Cargo project: a `Cargo.toml` and the workspace `cargo metadata` reports for it.
///
/// Instances are immutable and re-created on each project refresh, so the attached
/// [`CargoProject::user_data`] is flushed on refresh too.
pub struct CargoProject {
    pub(crate) manifest: Utf8PathBuf,
    pub(crate) vfs: Arc<Vfs>,
    pub(crate) user_disabled_features: UserDisabledFeatures,
    pub(crate) raw_workspace: Option<CargoWorkspace>,
    pub(crate) stdlib: Option<Arc<StandardLibrary>>,
    pub(crate) rustc_info: Option<RustcInfo>,
    pub(crate) workspace_status: UpdateStatus,
    pub(crate) stdlib_status: UpdateStatus,
    pub(crate) rustc_info_status: UpdateStatus,
    /// Problems of the last sync that didn't make it fail, e.g. a pinned toolchain that isn't
    /// installed.
    pub(crate) sync_warnings: Vec<String>,
    pub(crate) proc_macro_expander_path: Option<Utf8PathBuf>,
    /// Overrides the directory of [`CargoProject::working_directory`], e.g. with an in-memory
    /// directory in tests.
    pub(crate) root_dir: Option<VfsPath>,
    workspace: OnceLock<Option<CargoWorkspace>>,
    presentable_name: OnceLock<String>,
    user_data: UserDataMap,
}

impl CargoProject {
    pub(crate) fn new(manifest: Utf8PathBuf, vfs: Arc<Vfs>) -> CargoProject {
        CargoProject {
            manifest,
            vfs,
            user_disabled_features: UserDisabledFeatures::empty(),
            raw_workspace: None,
            stdlib: None,
            rustc_info: None,
            workspace_status: UpdateStatus::NeedsUpdate,
            stdlib_status: UpdateStatus::NeedsUpdate,
            rustc_info_status: UpdateStatus::NeedsUpdate,
            sync_warnings: Vec::new(),
            proc_macro_expander_path: None,
            root_dir: None,
            workspace: OnceLock::new(),
            presentable_name: OnceLock::new(),
            user_data: UserDataMap::new(),
        }
    }

    /// A copy with the same data and fresh caches and user data.
    pub(crate) fn copy(&self) -> CargoProject {
        CargoProject {
            manifest: self.manifest.clone(),
            vfs: self.vfs.clone(),
            user_disabled_features: self.user_disabled_features.clone(),
            raw_workspace: self.raw_workspace.clone(),
            stdlib: self.stdlib.clone(),
            rustc_info: self.rustc_info.clone(),
            workspace_status: self.workspace_status.clone(),
            stdlib_status: self.stdlib_status.clone(),
            rustc_info_status: self.rustc_info_status.clone(),
            sync_warnings: self.sync_warnings.clone(),
            proc_macro_expander_path: self.proc_macro_expander_path.clone(),
            root_dir: self.root_dir.clone(),
            workspace: OnceLock::new(),
            presentable_name: OnceLock::new(),
            user_data: UserDataMap::new(),
        }
    }

    pub fn manifest(&self) -> &Utf8Path {
        &self.manifest
    }

    /// The directory containing the manifest, where Cargo commands of the project run.
    pub fn working_directory(&self) -> &Utf8Path {
        self.manifest.parent().unwrap_or(Utf8Path::new(""))
    }

    pub fn root_dir(&self) -> Option<VfsPath> {
        let path = self
            .root_dir
            .clone()
            .unwrap_or_else(|| VfsPath::new_local(self.working_directory()));
        self.vfs.find_file(&path).map(|it| it.path())
    }

    pub fn workspace_root_dir(&self) -> Option<VfsPath> {
        self.raw_workspace.as_ref()?.workspace_root()
    }

    pub fn presentable_name(&self) -> &str {
        self.presentable_name.get_or_init(|| {
            let working_directory = self.working_directory();
            self.workspace()
                .and_then(|workspace| {
                    let mut candidates = workspace.packages().filter(|it| {
                        it.origin() == PackageOrigin::Workspace
                            && it.root_directory() == working_directory
                    });
                    let single = candidates.next()?;
                    candidates
                        .next()
                        .is_none()
                        .then(|| single.name().to_owned())
                })
                .unwrap_or_else(|| working_directory.file_name().unwrap_or("").to_owned())
        })
    }

    /// The workspace with the standard library attached and the user feature overrides applied.
    pub fn workspace(&self) -> Option<&CargoWorkspace> {
        self.workspace
            .get_or_init(|| {
                let raw_workspace = self.raw_workspace.as_ref()?;
                let enabled_features = self.user_disabled_features.pkg_root_to_enabled_features();
                let disabled_features = self.user_disabled_features.pkg_root_to_disabled_features();
                let Some(stdlib) = &self.stdlib else {
                    return Some(
                        if !self.user_disabled_features.is_empty()
                            || !rover_base::openapiext::is_unit_test_mode()
                        {
                            raw_workspace
                                .with_feature_overrides(enabled_features, disabled_features)
                        } else {
                            raw_workspace.clone()
                        },
                    );
                };
                let rustc_version = self.rustc_info.as_ref().and_then(|it| it.version.as_ref());
                Some(
                    raw_workspace
                        .with_stdlib(stdlib, raw_workspace.cfg_options().clone(), rustc_version)
                        .with_feature_overrides(enabled_features, disabled_features),
                )
            })
            .as_ref()
    }

    pub fn raw_workspace(&self) -> Option<&CargoWorkspace> {
        self.raw_workspace.as_ref()
    }

    pub fn rustc_info(&self) -> Option<&RustcInfo> {
        self.rustc_info.as_ref()
    }

    pub fn proc_macro_expander_path(&self) -> Option<&Utf8Path> {
        self.proc_macro_expander_path.as_deref()
    }

    pub fn workspace_status(&self) -> &UpdateStatus {
        &self.workspace_status
    }

    pub fn stdlib_status(&self) -> &UpdateStatus {
        &self.stdlib_status
    }

    pub fn rustc_info_status(&self) -> &UpdateStatus {
        &self.rustc_info_status
    }

    pub fn sync_warnings(&self) -> &[String] {
        &self.sync_warnings
    }

    pub fn merged_status(&self) -> UpdateStatus {
        self.workspace_status
            .merge(&self.stdlib_status)
            .merge(&self.rustc_info_status)
            .clone()
    }

    pub fn user_disabled_features(&self) -> &UserDisabledFeatures {
        &self.user_disabled_features
    }

    pub fn user_data(&self) -> &UserDataMap {
        &self.user_data
    }
}

impl fmt::Debug for CargoProject {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl fmt::Display for CargoProject {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "CargoProject(manifest = {})", self.manifest)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum UpdateStatus {
    UpToDate,
    NeedsUpdate,
    UpdateFailed(String),
}

impl UpdateStatus {
    fn priority(&self) -> u8 {
        match self {
            UpdateStatus::UpToDate => 0,
            UpdateStatus::NeedsUpdate => 1,
            UpdateStatus::UpdateFailed(_) => 2,
        }
    }

    pub fn merge<'a>(&'a self, status: &'a UpdateStatus) -> &'a UpdateStatus {
        if self.priority() >= status.priority() {
            self
        } else {
            status
        }
    }
}

impl fmt::Display for UpdateStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            UpdateStatus::UpToDate => f.write_str("UpToDate"),
            UpdateStatus::NeedsUpdate => f.write_str("NeedsUpdate"),
            UpdateStatus::UpdateFailed(reason) => f.write_str(reason),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RustcInfo {
    pub sysroot: String,
    pub version: Option<RustcVersion>,
    pub rustup_active_toolchain: Option<String>,
    pub targets: Option<Vec<String>>,
    /// In production it is always equal to [`RustcInfo::version`]. In unit tests it is the
    /// real, non-mocked toolchain version.
    pub real_version: Option<RustcVersion>,
}

impl RustcInfo {
    pub fn new(sysroot: impl Into<String>, version: Option<RustcVersion>) -> RustcInfo {
        RustcInfo {
            sysroot: sysroot.into(),
            real_version: version.clone(),
            version,
            rustup_active_toolchain: None,
            targets: None,
        }
    }
}

/// Discovers the toolchain or the Cargo project if the project model is not set up yet. Without
/// `explicit_request`, only the first call per project has an effect. Returns whether a setup
/// was started.
pub fn guess_and_setup_rust_project(
    service: &Arc<CargoProjectsServiceImpl>,
    explicit_request: bool,
) -> bool {
    if !explicit_request && service.take_project_discovery_attempt() {
        return false;
    }

    let rust_settings = service.rust_settings();
    let has_valid_toolchain = rust_settings
        .toolchain()
        .is_some_and(|it| it.looks_like_valid_toolchain());
    if !has_valid_toolchain {
        discover_toolchain(service);
        return true;
    }
    if !service.has_at_least_one_valid_project() {
        service.discover_and_refresh();
        return true;
    }
    false
}

fn discover_toolchain(service: &Arc<CargoProjectsServiceImpl>) {
    let Some(toolchain) = suggest() else {
        return;
    };
    let rust_settings = service.rust_settings();
    let old_toolchain = rust_settings.toolchain();
    if old_toolchain.is_some_and(|it| it.looks_like_valid_toolchain()) {
        return;
    }

    rust_settings.modify(|it| it.set_toolchain(Some(toolchain.as_ref())));

    let tool = if toolchain.is_rustup_available() {
        RsBundle::message("notification.content.rustup", &[])
    } else {
        RsBundle::message(
            "notification.content.cargo.at",
            &[&toolchain.presentable_location()],
        )
    };
    service.notifications().notify(Notification::new(
        "",
        RsBundle::message("notification.content.using", &[&tool]),
        NotificationSeverity::Information,
    ));
    service.discover_and_refresh();
}

/// The source, test and excluded folders of a content root, the equivalent of IntelliJ's
/// `ContentEntry`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentEntry {
    pub root: VfsPath,
    pub source_folders: Vec<SourceFolder>,
    pub exclude_folders: Vec<VfsPath>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SourceFolder {
    pub path: VfsPath,
    pub is_test_source: bool,
}

impl ContentEntry {
    pub fn new(root: VfsPath) -> ContentEntry {
        ContentEntry {
            root,
            source_folders: Vec::new(),
            exclude_folders: Vec::new(),
        }
    }

    pub fn setup(&mut self, vfs: &Vfs, content_root: &VfsPath) {
        ContentEntryWrapper::new(self).setup(vfs, content_root);
    }
}

/// Adds folders to a [`ContentEntry`] unless they were already known when it was wrapped.
pub struct ContentEntryWrapper<'a> {
    content_entry: &'a mut ContentEntry,
    known_folders: FxHashSet<VfsPath>,
}

impl<'a> ContentEntryWrapper<'a> {
    pub fn new(content_entry: &'a mut ContentEntry) -> ContentEntryWrapper<'a> {
        let known_folders = content_entry
            .source_folders
            .iter()
            .map(|it| it.path.clone())
            .chain(content_entry.exclude_folders.iter().cloned())
            .collect();
        ContentEntryWrapper {
            content_entry,
            known_folders,
        }
    }

    pub fn add_exclude_folder(&mut self, path: VfsPath) {
        if self.known_folders.contains(&path) {
            return;
        }
        self.content_entry.exclude_folders.push(path);
    }

    pub fn add_source_folder(&mut self, path: VfsPath, is_test_source: bool) {
        if self.known_folders.contains(&path) {
            return;
        }
        self.content_entry.source_folders.push(SourceFolder {
            path,
            is_test_source,
        });
    }

    /// Marks the conventional Cargo source, test and target directories of `content_root`.
    pub fn setup(&mut self, vfs: &Vfs, content_root: &VfsPath) {
        let find_child = |dir_name: &str| {
            vfs.find_file(&content_root.join(dir_name))
                .map(|it| it.path())
        };
        for path in ProjectLayout::SOURCES
            .iter()
            .filter_map(|it| find_child(it))
        {
            self.add_source_folder(path, false);
        }
        for path in ProjectLayout::TESTS.iter().filter_map(|it| find_child(it)) {
            self.add_source_folder(path, true);
        }
        if let Some(path) = find_child(ProjectLayout::TARGET) {
            self.add_exclude_folder(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_status_merge() {
        let failed = UpdateStatus::UpdateFailed("reason".to_owned());
        assert_eq!(
            UpdateStatus::UpToDate.merge(&UpdateStatus::NeedsUpdate),
            &UpdateStatus::NeedsUpdate
        );
        assert_eq!(UpdateStatus::NeedsUpdate.merge(&failed), &failed);
        assert_eq!(failed.merge(&UpdateStatus::UpToDate), &failed);
        assert_eq!(failed.to_string(), "reason");
    }

    #[test]
    fn content_entry_setup() {
        let vfs = Vfs::new();
        let root = VfsPath::new_memory("/project");
        for file in [
            "src/lib.rs",
            "tests/it.rs",
            "target/debug/out",
            "benches/b.rs",
        ] {
            vfs.write_file(&root.join(file), "").unwrap();
        }
        let mut entry = ContentEntry::new(root.clone());
        entry.exclude_folders.push(root.join("target"));
        entry.setup(&vfs, &root);
        assert_eq!(
            entry.source_folders,
            [
                SourceFolder {
                    path: root.join("src"),
                    is_test_source: false
                },
                SourceFolder {
                    path: root.join("tests"),
                    is_test_source: true
                },
                SourceFolder {
                    path: root.join("benches"),
                    is_test_source: true
                },
            ]
        );
        assert_eq!(entry.exclude_folders, [root.join("target")]);
    }
}
