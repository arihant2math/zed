//! The project model of the server: the services of the engine, Cargo workspace discovery
//! through `cargo metadata`, and the indexing of the files of all packages.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};

use camino::{Utf8Path, Utf8PathBuf};
use parking_lot::Mutex;
use parking_lot::RwLock;
use rover_base::ids::FileId;
use rover_base::notifications::{Notification, NotificationSink};
use rover_base::openapiext::is_unit_test_mode;
use rover_base::settings::{RsCodeInsightSettings, RsProjectCodeInsightSettings};
use rover_base::task_queue::RsProjectTaskQueueService;
use rover_base::vfs::VfsPath;
use rover_cargo::project::model::impl_::CargoProjectsServiceImpl;
use rover_cargo::project::model::workspace_discovery::{
    ManifestCache, discover_workspaces, is_managed_location, package_manifest_of,
};
use rover_cargo::project::model::{
    CargoEventListener, CargoProject, CargoProjectsService, CargoRefreshStatus, UpdateStatus,
};
use rover_cargo::project::settings::{
    RsExternalLinterProjectSettingsService, RustProjectSettingsService,
    RustfmtProjectSettingsService,
};
use rover_cargo::project::workspace::{FeatureActivation, PackageOrigin};
use rover_cargo::toolchain::suggest;
use rover_core::crate_::impl_::CrateGraphServiceImpl;
use rover_core::crate_::{CrateGraphService, CrateGraphServiceExt, CratePersistentId, CrateRef};
use rover_core::macros::{MacroExpansionManagerWaker, build_script_rerun_if_changed};
use rover_core::persistent_caches::{PersistentCacheKey, PersistentCaches};
use rover_core::psi::rs_psi_manager::RsPsiManager;
use rover_core::resolve2::DefMapServiceExt;
use rover_core::stubs::stub_indexing::register_stub_indexing;
use rover_db::index::SourceRootKind;

use crate::config::{CargoFeaturesOption, CargoOptions};
use rover_db::{Change, RoverDb};
use rover_ide::folding::RsCodeFoldingSettings;
use rover_ide::folding::impl_::RsCodeFoldingSettingsImpl;
use rover_toml::crates::local::{
    CratesLocalIndexService, CratesLocalIndexServiceImpl, CratesLocalIndexUpdater,
};
use rustc_hash::FxHashSet;

/// Something the project model wants the client to know.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProjectEvent {
    /// A Cargo sync started.
    Loading,
    /// The Cargo projects were synced and their files indexed; `pending` more are still
    /// loading.
    Loaded {
        projects: Vec<ProjectSummary>,
        files: usize,
        pending: usize,
    },
    /// A Cargo sync failed.
    Failed { message: String },
    /// The engine notified the user, e.g. about an unsupported toolchain.
    Message { message: String },
}

/// The state of a loaded Cargo project, as reported to the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectSummary {
    pub name: String,
    /// The target of a cross-compiled workspace, from its Cargo config.
    pub target: Option<String>,
    pub members: usize,
    /// Why the project failed to load.
    pub error: Option<String>,
    /// Problems of the last sync that didn't make it fail.
    pub warnings: Vec<String>,
}

impl ProjectSummary {
    fn new(project: &CargoProject) -> ProjectSummary {
        let workspace = project.workspace();
        let members = workspace.map_or(0, |workspace| {
            workspace
                .packages()
                .filter(|it| it.origin() == PackageOrigin::Workspace)
                .count()
        });
        let host = project
            .rustc_info()
            .and_then(|it| it.version.as_ref())
            .map(|it| it.host.as_str());
        let target = project
            .raw_workspace()
            .and_then(|workspace| workspace.cargo_config().build_targets.first())
            .filter(|target| Some(target.as_str()) != host)
            .cloned();
        let error = match project.merged_status() {
            UpdateStatus::UpdateFailed(reason) => Some(reason),
            _ => None,
        };
        ProjectSummary {
            name: project.presentable_name().to_owned(),
            target,
            members,
            error,
            warnings: project.sync_warnings().to_vec(),
        }
    }
}

impl std::fmt::Display for ProjectSummary {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.name)?;
        if let Some(error) = &self.error {
            write!(f, " failed: {error}")?;
        } else {
            write!(f, " (")?;
            if let Some(target) = &self.target {
                write!(f, "{target}, ")?;
            }
            let plural = if self.members == 1 { "" } else { "s" };
            write!(f, "{} member{plural})", self.members)?;
        }
        if !self.warnings.is_empty() {
            write!(f, ": {}", self.warnings.join(" "))?;
        }
        Ok(())
    }
}

pub type ProjectEventSink = Arc<dyn Fn(ProjectEvent) + Send + Sync>;

/// Directories never indexed below a package root.
const SKIPPED_DIRECTORIES: &[&str] = &["target", ".git", "node_modules"];

/// The engine services of a database and the Cargo projects loaded into it.
pub struct ProjectModel {
    cargo_projects: Arc<CargoProjectsServiceImpl>,
    settings: Arc<RustProjectSettingsService>,
    events: Arc<RwLock<Option<ProjectEventSink>>>,
    discover_workspaces: AtomicBool,
    /// The local workspace folders.
    roots: RwLock<Vec<Utf8PathBuf>>,
    /// The workspace manifests passed to Cargo so far, loaded or not.
    requested: Mutex<FxHashSet<Utf8PathBuf>>,
    /// The manifests being attached, until a project loads them.
    attaching: Arc<Mutex<FxHashSet<Utf8PathBuf>>>,
}

impl ProjectModel {
    /// Registers the engine services in `db`.
    pub fn install(db: &Arc<RoverDb>) -> Arc<ProjectModel> {
        if let Some(model) = db.try_service::<ProjectModel>() {
            return model;
        }
        RsPsiManager::install(db);
        register_stub_indexing(db);

        let settings = Arc::new(RustProjectSettingsService::default());
        if settings.toolchain().is_none()
            && let Some(toolchain) = suggest()
        {
            settings.modify(|state| state.set_toolchain(Some(&*toolchain)));
        }
        db.register_service(settings.clone());
        db.register_service(Arc::new(RustfmtProjectSettingsService::default()));
        db.register_service(Arc::new(RsExternalLinterProjectSettingsService::default()));
        db.register_service(Arc::new(RwLock::new(RsCodeInsightSettings::default())));
        db.register_service(Arc::new(RwLock::new(
            RsProjectCodeInsightSettings::default(),
        )));
        db.register_service::<dyn RsCodeFoldingSettings>(Arc::new(
            RsCodeFoldingSettingsImpl::default(),
        ));

        let events: Arc<RwLock<Option<ProjectEventSink>>> = Arc::default();
        let task_queue = Arc::new(RsProjectTaskQueueService::new(None));
        db.register_service(task_queue.clone());
        let cargo_projects = CargoProjectsServiceImpl::new(
            db.vfs().clone(),
            settings.clone(),
            task_queue,
            Arc::new(EventNotificationSink {
                events: events.clone(),
            }),
        );
        cargo_projects.subscribe(db.cargo_event_listener());
        let attaching: Arc<Mutex<FxHashSet<Utf8PathBuf>>> = Arc::default();
        cargo_projects.subscribe(Arc::new(PackageIndexer {
            db: Arc::downgrade(db),
            events: events.clone(),
            attaching: attaching.clone(),
        }));
        db.register_service::<dyn CargoProjectsService>(cargo_projects.clone());
        db.register_service(cargo_projects.clone());
        cargo_projects.subscribe(Arc::new(MacroExpansionManagerWaker::new(Arc::downgrade(
            db,
        ))));
        db.register_service(Arc::new(Arc::downgrade(db)));
        db.register_service::<dyn CrateGraphService>(Arc::new(CrateGraphServiceImpl::new(db)));
        db.register_service::<dyn CratesLocalIndexService>(CratesLocalIndexServiceImpl::new(db));
        db.register_service(CratesLocalIndexUpdater::new(db));

        let model = Arc::new(ProjectModel {
            cargo_projects,
            settings,
            events,
            discover_workspaces: AtomicBool::new(true),
            roots: RwLock::default(),
            requested: Mutex::default(),
            attaching,
        });
        db.register_service(model.clone());
        model
    }

    pub fn set_event_sink(&self, sink: ProjectEventSink) {
        *self.events.write() = Some(sink);
    }

    pub fn settings(&self) -> &Arc<RustProjectSettingsService> {
        &self.settings
    }

    /// Applies the `cargo` options: automatic reloading and the initially enabled features.
    pub fn configure_cargo(&self, options: &CargoOptions) {
        let feature_activation = match options.features {
            CargoFeaturesOption::Default => FeatureActivation::CargoDefault,
            CargoFeaturesOption::All => FeatureActivation::All,
        };
        self.settings.modify(|state| {
            state.auto_update_enabled = options.auto_reload;
            state.auto_update_delay_ms = options.auto_reload_delay_ms;
            state.feature_activation = feature_activation;
        });
        self.discover_workspaces
            .store(options.discover_workspaces, Ordering::Relaxed);
    }

    /// A file was saved: changes of `Cargo.toml` and of the `cargo:rerun-if-changed` inputs of
    /// build scripts schedule a debounced reload of the projects, which runs the build scripts
    /// again.
    pub fn file_saved(&self, path: &VfsPath) {
        let projects = self.cargo_projects.all_projects();
        if projects.is_empty() {
            return;
        }
        if matches!(path.name(), "Cargo.toml" | "Cargo.lock")
            || is_build_script_input(&projects, path)
        {
            self.cargo_projects.schedule_auto_refresh();
        }
    }

    /// Uses the toolchain in `home` (the directory of `cargo` and `rustc`).
    pub fn set_toolchain_home(&self, home: &Utf8Path) {
        match rover_cargo::toolchain::get_toolchain(home) {
            Some(toolchain) => self
                .settings
                .modify(|state| state.set_toolchain(Some(&*toolchain))),
            None => tracing::warn!("no Rust toolchain in {home}"),
        }
    }

    /// Discovers the Cargo projects of the workspace folders and starts syncing them:
    /// `Cargo.toml` in a folder and the independent workspaces nested in it or, without
    /// workspace discovery, `Cargo.toml` in a folder or else in its direct subdirectories.
    pub fn load(&self, roots: &[VfsPath], linked_projects: &[Utf8PathBuf]) {
        let discover = self.discover_workspaces.load(Ordering::Relaxed);
        let mut manifests: Vec<Utf8PathBuf> = linked_projects.to_vec();
        for root in roots {
            let Some(root) = root.as_local() else {
                continue;
            };
            if discover {
                manifests.extend(discover_workspaces(root));
            } else {
                manifests.extend(discover_manifests(root));
            }
        }
        let mut seen = FxHashSet::default();
        manifests.retain(|it| seen.insert(it.clone()));
        let mut cache = ManifestCache::default();
        self.requested.lock().extend(
            manifests
                .iter()
                .flat_map(|it| [it.clone(), cache.workspace_root(it)]),
        );
        *self.roots.write() = roots
            .iter()
            .filter_map(|it| it.as_local().map(ToOwned::to_owned))
            .collect();
        self.cargo_projects
            .set_content_roots(roots.iter().filter(|it| it.is_local()).cloned().collect());
        if manifests.is_empty() {
            tracing::info!("no Cargo.toml found in {roots:?}");
            self.emit(ProjectEvent::Failed {
                message: "No Cargo.toml found in the workspace".to_owned(),
            });
            return;
        }
        tracing::info!("attaching Cargo projects {manifests:?}");
        self.emit(ProjectEvent::Loading);
        // The projects of the folders load together; every other workspace loads on its own,
        // so that a slow or failing one doesn't hold back the others.
        let (primary, nested): (Vec<Utf8PathBuf>, Vec<Utf8PathBuf>) =
            manifests.into_iter().partition(|manifest| {
                linked_projects.contains(manifest)
                    || roots
                        .iter()
                        .filter_map(VfsPath::as_local)
                        .any(|root| manifest.parent() == Some(root))
            });
        let projects = self.cargo_projects.all_projects();
        self.attaching.lock().extend(
            primary
                .iter()
                .chain(&nested)
                .filter(|manifest| !is_loaded(&projects, manifest))
                .cloned(),
        );
        if !primary.is_empty() {
            self.cargo_projects.attach_cargo_projects(&primary);
        }
        for manifest in &nested {
            self.cargo_projects.attach_cargo_project(manifest);
        }
    }

    /// A file was opened: loads the workspace of its package unless a loaded project already
    /// contains the package, e.g. for a nested workspace that the workspace of the folder
    /// doesn't include. Only files in the workspace folders start a project, and never those
    /// that Cargo or rustup manage.
    pub fn file_opened(&self, path: &VfsPath) {
        if !self.discover_workspaces.load(Ordering::Relaxed) {
            return;
        }
        let Some(path) = path.as_local() else {
            return;
        };
        let in_roots = self.roots.read().iter().any(|root| {
            path.strip_prefix(root)
                .is_ok_and(|relative| !is_managed_location(relative))
        });
        if !in_roots || !(path.extension() == Some("rs") || path.file_name() == Some("Cargo.toml"))
        {
            return;
        }
        let Some(package_manifest) = package_manifest_of(path) else {
            return;
        };
        let Some(package_dir) = package_manifest.parent() else {
            return;
        };
        let workspace_manifest = ManifestCache::default().workspace_root(&package_manifest);
        if self.requested.lock().contains(&workspace_manifest) {
            return;
        }
        // A package that another workspace depends on through a path is loaded again with
        // its own workspace, which has the right target and features, unless it has none.
        let standalone = workspace_manifest == package_manifest;
        let projects = self.cargo_projects.all_projects();
        let loaded = projects.iter().any(|project| {
            project.manifest() == workspace_manifest
                || project.workspace().is_some_and(|workspace| {
                    workspace.packages().any(|package| {
                        package.root_directory() == package_dir
                            && (standalone || package.origin() == PackageOrigin::Workspace)
                    })
                })
        });
        if loaded || !self.requested.lock().insert(workspace_manifest.clone()) {
            return;
        }
        tracing::info!("attaching the Cargo project {workspace_manifest} of {path}");
        self.emit(ProjectEvent::Loading);
        self.attaching.lock().insert(workspace_manifest.clone());
        self.cargo_projects
            .attach_cargo_project(&workspace_manifest);
    }

    /// Detaches the projects outside of `roots` and loads the new ones.
    pub fn update_roots(&self, roots: &[VfsPath]) {
        for project in self.cargo_projects.all_projects() {
            let manifest = VfsPath::new_local(project.manifest());
            if !roots.iter().any(|root| manifest.starts_with(root)) {
                self.requested.lock().remove(project.manifest());
                self.cargo_projects.detach_cargo_project(&project);
            }
        }
        self.load(roots, &[]);
    }

    /// Re-runs `cargo metadata` for all projects, or for the project of `manifest`.
    pub fn refresh(&self, manifest: Option<&Utf8Path>) -> bool {
        if self.cargo_projects.all_projects().is_empty() {
            return false;
        }
        self.emit(ProjectEvent::Loading);
        match manifest {
            Some(manifest)
                if !self
                    .cargo_projects
                    .all_projects()
                    .iter()
                    .any(|it| it.manifest() == manifest) =>
            {
                self.cargo_projects.attach_cargo_project(manifest)
            }
            _ => {
                self.cargo_projects.refresh_all_projects();
                true
            }
        }
    }

    fn emit(&self, event: ProjectEvent) {
        emit(&self.events, event);
    }
}

/// Whether `path` is (in) a `cargo:rerun-if-changed` input of the build script of a package.
fn is_build_script_input(projects: &[Arc<CargoProject>], path: &VfsPath) -> bool {
    let Some(path) = path.as_local() else {
        return false;
    };
    projects
        .iter()
        .filter_map(|project| project.workspace())
        .flat_map(|workspace| workspace.packages())
        .filter(|package| package.origin() == PackageOrigin::Workspace)
        .any(|package| {
            let root = package.content_root();
            let (Some(out_dir), Some(root)) = (package.out_dir(), root.as_local()) else {
                return false;
            };
            out_dir.as_local().is_some_and(|out_dir| {
                build_script_rerun_if_changed(out_dir, root)
                    .iter()
                    .any(|input| path.starts_with(input))
            })
        })
}

/// Whether a project loads the workspace or package of `manifest`.
fn is_loaded(projects: &[Arc<CargoProject>], manifest: &Utf8Path) -> bool {
    projects.iter().any(|project| {
        project.manifest() == manifest
            || project.workspace().is_some_and(|workspace| {
                workspace.packages().any(|package| {
                    package.origin() == PackageOrigin::Workspace
                        && manifest.parent() == Some(package.root_directory().as_path())
                })
            })
    })
}

fn emit(events: &RwLock<Option<ProjectEventSink>>, event: ProjectEvent) {
    if let Some(sink) = &*events.read() {
        sink(event);
    }
}

fn discover_manifests(root: &Utf8Path) -> Vec<Utf8PathBuf> {
    let manifest = root.join("Cargo.toml");
    if manifest.is_file() {
        return vec![manifest];
    }
    let Ok(entries) = root.read_dir_utf8() else {
        return Vec::new();
    };
    let mut manifests: Vec<Utf8PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path().join("Cargo.toml"))
        .filter(|manifest| manifest.is_file())
        .collect();
    manifests.sort();
    manifests
}

struct EventNotificationSink {
    events: Arc<RwLock<Option<ProjectEventSink>>>,
}

impl NotificationSink for EventNotificationSink {
    fn notify(&self, notification: Notification) {
        tracing::info!("{}", notification.content);
        emit(
            &self.events,
            ProjectEvent::Message {
                message: notification.content,
            },
        );
    }
}

/// Indexes the files of all packages once the Cargo projects are synced, marking the files of
/// dependencies and the standard library as library files.
struct PackageIndexer {
    db: Weak<RoverDb>,
    events: Arc<RwLock<Option<ProjectEventSink>>>,
    attaching: Arc<Mutex<FxHashSet<Utf8PathBuf>>>,
}

impl CargoEventListener for PackageIndexer {
    fn cargo_projects_updated(
        &self,
        _service: &dyn CargoProjectsService,
        projects: &[Arc<CargoProject>],
    ) {
        let Some(db) = self.db.upgrade() else {
            return;
        };
        let mut workspace_roots = Vec::new();
        let mut library_roots = Vec::new();
        // The stdlib crates include modules from outside of their packages, e.g. `core::arch`
        // from `library/stdarch`, so the whole stdlib source directory holds library files.
        let mut stdlib_source_dirs: FxHashSet<Utf8PathBuf> = FxHashSet::default();
        for package in projects
            .iter()
            .filter_map(|project| project.workspace())
            .flat_map(|workspace| workspace.packages())
        {
            let root = package.content_root();
            if !root.is_local() {
                continue;
            }
            match package.origin() {
                PackageOrigin::Workspace => workspace_roots.push(root),
                origin => {
                    if origin == PackageOrigin::Stdlib
                        && let Some(source_dir) = root.as_local().and_then(Utf8Path::parent)
                    {
                        stdlib_source_dirs.insert(source_dir.to_owned());
                    }
                    library_roots.push(root);
                }
            }
        }
        workspace_roots.sort();
        workspace_roots.dedup();
        library_roots.sort();
        library_roots.dedup();

        let local_roots = |roots: &[VfsPath]| -> FxHashSet<Utf8PathBuf> {
            roots
                .iter()
                .filter_map(|root| root.as_local().map(Utf8Path::to_owned))
                .collect()
        };
        let mut classifier_roots = local_roots(&library_roots);
        classifier_roots.extend(stdlib_source_dirs);
        let workspace_for_classifier = local_roots(&workspace_roots);
        db.set_source_root_classifier(move |_, path| {
            let Some(path) = path.as_local() else {
                return SourceRootKind::Workspace;
            };
            let under = |roots: &FxHashSet<Utf8PathBuf>| {
                path.ancestors().any(|ancestor| roots.contains(ancestor))
            };
            if under(&classifier_roots) && !under(&workspace_for_classifier) {
                SourceRootKind::Library
            } else {
                SourceRootKind::Workspace
            }
        });

        attach_persistent_caches(&db, projects);

        let mut change = Change::new();
        let mut files = 0;
        let roots: Vec<VfsPath> = workspace_roots.into_iter().chain(library_roots).collect();
        for root in &roots {
            if let Some(local) = root.as_local() {
                for file in source_files(local) {
                    change.reload_file(VfsPath::new_local(file));
                    files += 1;
                }
            }
        }
        if let Err(error) = db.apply_change(change) {
            tracing::error!("failed to index the packages: {error}");
        }
        tracing::info!("indexed {files} files of {} Cargo projects", projects.len());
        let pending = {
            let mut attaching = self.attaching.lock();
            attaching.retain(|manifest| !is_loaded(projects, manifest));
            attaching.len()
        };
        emit(
            &self.events,
            ProjectEvent::Loaded {
                projects: projects
                    .iter()
                    .map(|project| ProjectSummary::new(project))
                    .collect(),
                files,
                pending,
            },
        );
        build_open_files_def_maps(&db);
    }

    fn on_refresh_finished(&self, status: CargoRefreshStatus) {
        if status != CargoRefreshStatus::Success {
            self.attaching.lock().clear();
        }
        if status == CargoRefreshStatus::Failure {
            emit(
                &self.events,
                ProjectEvent::Failed {
                    message: "Failed to sync the Cargo projects".to_owned(),
                },
            );
        }
    }
}

/// Builds the def maps of the crates of the packages with open files and of the packages they
/// depend on. Runs before the macro expansion task builds the def maps of all crates, so the
/// analysis of the open files, which needs the def maps of all crates of the package of every
/// file it looks into, doesn't wait for unrelated crates.
fn build_open_files_def_maps(db: &RoverDb) {
    let open_files = db.vfs().overlays();
    if open_files.is_empty() {
        return;
    }
    let snapshot = db.snapshot();
    let result = snapshot.run(|snapshot| {
        let db = snapshot.db();
        let Some(cargo_projects) = db.cargo_projects() else {
            return;
        };
        let crate_graph = db.crate_graph();
        let package_crates = |file_id: FileId| -> Vec<CrateRef> {
            let Some(package) = db
                .file_path(file_id)
                .and_then(|path| cargo_projects.find_package_for_file(&path))
            else {
                return Vec::new();
            };
            package
                .targets()
                .filter_map(|target| db.vfs().file_id(&target.crate_root()))
                .filter_map(|root| crate_graph.find_crate_by_root_mod(db, root))
                .collect()
        };
        let open_crates: FxHashSet<CrateRef> = open_files
            .iter()
            .flat_map(|&file_id| package_crates(file_id))
            .collect();
        let dependency_roots: FxHashSet<FileId> = open_crates
            .iter()
            .flat_map(|crate_| crate_.flat_dependencies().iter())
            .filter_map(|dependency| dependency.root_mod_file())
            .collect();
        let mut crate_ids: Vec<CratePersistentId> = dependency_roots
            .into_iter()
            .flat_map(package_crates)
            .chain(open_crates)
            .filter_map(|crate_| crate_.id())
            .collect();
        crate_ids.sort_unstable();
        crate_ids.dedup();
        if !crate_ids.is_empty() {
            db.def_map_service()
                .get_or_update_if_needed_list(db, &crate_ids);
        }
    });
    if result.is_err() {
        tracing::debug!("building the def maps of the open files was cancelled");
    }
}

/// Attaches the on-disk caches of the workspace before its files are indexed, so that the stubs
/// of library files and the macro expansions computed by a previous session are reused. The
/// caches are keyed by the toolchain and the `Cargo.lock` files of the projects.
fn attach_persistent_caches(db: &RoverDb, projects: &[Arc<CargoProject>]) {
    if is_unit_test_mode() || std::env::var_os("ROVER_NO_PERSISTENT_CACHES").is_some() {
        return;
    }
    let Some(dir) = projects.first().and_then(|project| {
        PersistentCaches::default_dir(project.working_directory().as_std_path())
    }) else {
        return;
    };
    let mut toolchains: Vec<String> = projects
        .iter()
        .filter_map(|project| project.rustc_info())
        .map(|info| format!("{:?} {}", info.version, info.sysroot))
        .collect();
    toolchains.sort();
    toolchains.dedup();
    let mut lock_files: Vec<Utf8PathBuf> = projects
        .iter()
        .map(|project| {
            project
                .workspace_root_dir()
                .and_then(|root| root.as_local().map(|root| root.join("Cargo.lock")))
                .unwrap_or_else(|| project.working_directory().join("Cargo.lock"))
        })
        .collect();
    lock_files.sort();
    lock_files.dedup();
    let lock_files: Vec<Vec<u8>> = lock_files
        .iter()
        .map(|path| std::fs::read(path).unwrap_or_default())
        .collect();
    let key = PersistentCacheKey::new(toolchains.join("\n"), lock_files.iter().map(Vec::as_slice));
    PersistentCaches::attach(db, &dir, key);
}

/// The Rust sources and manifests below `root`.
fn source_files(root: &Utf8Path) -> Vec<Utf8PathBuf> {
    let mut files = Vec::new();
    let mut stack = vec![root.to_owned()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = dir.read_dir_utf8() else {
            continue;
        };
        for entry in entries.filter_map(Result::ok) {
            let path = entry.path();
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_dir() {
                if !SKIPPED_DIRECTORIES.contains(&entry.file_name()) {
                    stack.push(path.to_owned());
                }
            } else if path.extension() == Some("rs") {
                files.push(path.to_owned());
            }
        }
    }
    files.sort();
    files
}
