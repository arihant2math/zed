//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/project/model/impl/CargoProjectImpl.kt

use std::fmt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};
use std::time::Duration;

use camino::{Utf8Path, Utf8PathBuf};
use indexmap::IndexMap;
use parking_lot::{Mutex, RwLock};
use rover_base::bundle::RsBundle;
use rover_base::notifications::{Notification, NotificationSeverity, NotificationSink};
use rover_base::openapiext::{TaskResult, is_unit_test_mode};
use rover_base::stdext::{AsyncValue, CompletableFuture, FutureError, UtilsPathExt};
use rover_base::task_queue::RsProjectTaskQueueService;
use rover_base::vfs::{Vfs, VfsListenerId, VfsPath};
use rustc_hash::{FxHashMap, FxHashSet};
use serde::{Deserialize, Serialize};

use crate::cargo::{CargoConstants, ProjectLayout};
use crate::project::model::{
    CargoEventListener, CargoProject, CargoProjectsFuture, CargoProjectsService,
    CargoRefreshStatus, ContentEntry, ContentEntryWrapper, RustcInfo, UpdateStatus,
};
use crate::project::settings::{
    DynSettingsChangedEvent, RustProjectSettingsService, SettingsListenerId, toolchain,
};
use crate::project::workspace::{
    CargoWorkspace, FeatureState, Package, PackageFeature, PackageOrigin, PackageRoot,
    StandardLibrary, Target,
};
use crate::toolchain::rs_toolchain_base::find_proc_macro_expander_executable_path;
use crate::toolchain::tools::{CargoProjectContext, CargoProjectInfo};
use crate::toolchain::{MIN_SUPPORTED_TOOLCHAIN, RsToolchainBase};
use crate::util::AutoInjectedCrates;

use super::cargo_package_index::LightDirectoryIndex;
use super::cargo_sync_task::SyncEventSink;
use super::user_disabled_features_holder::system_independent_path;
use super::{
    CargoEventService, CargoPackageIndex, CargoSyncTask, CargoTomlWatcher, RefreshDebouncer,
    SyncEvent, UserDisabledFeatures, UserDisabledFeaturesHolder, VFileEvent,
};

/// Disables refreshing the projects read by [`CargoProjectsServiceImpl::load_state`] when set
/// to `true`.
pub const CARGO_DISABLE_PROJECT_REFRESH_ON_CREATION: &str =
    "cargo.disable.project.refresh.on.creation";

/// Locates the proc macro expander executable of a toolchain with the given sysroot, overriding
/// [`find_proc_macro_expander_executable_path`].
pub type ProcMacroExpanderLocator =
    dyn Fn(&Arc<dyn RsToolchainBase>, &str) -> Option<Utf8PathBuf> + Send + Sync;

/// The persisted list of attached Cargo projects.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CargoProjectsState {
    /// The manifests of the projects.
    pub cargo_projects: Vec<String>,
}

pub struct CargoProjectsServiceImpl {
    this: Weak<CargoProjectsServiceImpl>,
    vfs: Arc<Vfs>,
    rust_settings: Arc<RustProjectSettingsService>,
    task_queue: Arc<RsProjectTaskQueueService>,
    notifications: Arc<dyn NotificationSink>,
    /// The heart of the project model. Care must be taken to ensure this is thread-safe, and
    /// that refreshes are scheduled after the set of projects changes.
    projects: AsyncValue<Vec<Arc<CargoProject>>>,
    /// Maps files to the containing Cargo project; built lazily after each change.
    directory_index: Mutex<Option<Arc<LightDirectoryIndex<Arc<CargoProject>>>>>,
    package_index: CargoPackageIndex,
    event_service: Arc<CargoEventService>,
    user_disabled_features_holder: UserDisabledFeaturesHolder,
    listeners: RwLock<Vec<Arc<dyn CargoEventListener>>>,
    initialized: AtomicBool,
    is_legacy_rust_notification_showed: AtomicBool,
    project_discovery_attempted: AtomicBool,
    content_roots: RwLock<Vec<VfsPath>>,
    content_entries: RwLock<Vec<ContentEntry>>,
    proc_macro_expander_locator: RwLock<Option<Arc<ProcMacroExpanderLocator>>>,
    settings_listener: Mutex<Option<SettingsListenerId>>,
    vfs_listener: Mutex<Option<VfsListenerId>>,
    auto_refresh: RefreshDebouncer,
}

impl CargoProjectsServiceImpl {
    pub fn new(
        vfs: Arc<Vfs>,
        rust_settings: Arc<RustProjectSettingsService>,
        task_queue: Arc<RsProjectTaskQueueService>,
        notifications: Arc<dyn NotificationSink>,
    ) -> Arc<CargoProjectsServiceImpl> {
        let service = Arc::new_cyclic(|this| CargoProjectsServiceImpl {
            this: this.clone(),
            package_index: CargoPackageIndex::new(vfs.clone()),
            vfs,
            rust_settings,
            task_queue,
            notifications,
            projects: AsyncValue::new(Vec::new()),
            directory_index: Mutex::new(None),
            event_service: Arc::new(CargoEventService::new()),
            user_disabled_features_holder: UserDisabledFeaturesHolder::new(),
            listeners: RwLock::new(Vec::new()),
            initialized: AtomicBool::new(false),
            is_legacy_rust_notification_showed: AtomicBool::new(false),
            project_discovery_attempted: AtomicBool::new(false),
            content_roots: RwLock::new(Vec::new()),
            content_entries: RwLock::new(Vec::new()),
            proc_macro_expander_locator: RwLock::new(None),
            settings_listener: Mutex::new(None),
            vfs_listener: Mutex::new(None),
            auto_refresh: RefreshDebouncer::new({
                let this = this.clone();
                move || {
                    if let Some(service) = this.upgrade() {
                        service.refresh_all_projects();
                    }
                }
            }),
        });
        service.subscribe_to_changes();
        service
    }

    fn subscribe_to_changes(&self) {
        if !is_unit_test_mode() {
            let this = self.this.clone();
            let cargo_projects: Weak<dyn CargoProjectsService> = self.this.clone();
            let watcher = CargoTomlWatcher::new(
                cargo_projects,
                Arc::downgrade(&self.event_service),
                move || {
                    if let Some(service) = this.upgrade() {
                        service.schedule_auto_refresh();
                    }
                },
            );
            let id = self.vfs.subscribe(move |events| {
                let events: Vec<VFileEvent> = events.iter().map(VFileEvent::from).collect();
                watcher.after(&events);
            });
            *self.vfs_listener.lock() = Some(id);
        }

        let this = self.this.clone();
        let id =
            self.rust_settings
                .subscribe(Arc::new(move |event: &dyn DynSettingsChangedEvent| {
                    if !event.affects_cargo_metadata() {
                        return;
                    }
                    if let Some(service) = this.upgrade() {
                        service.refresh_all_projects();
                    }
                }));
        *self.settings_listener.lock() = Some(id);
    }

    /// Refreshes all projects once the manifests stay unchanged for the configured delay, if
    /// automatic updates are enabled. Called on every relevant `Cargo.toml` change.
    pub fn schedule_auto_refresh(&self) {
        if !self.rust_settings.auto_update_enabled() {
            return;
        }
        let delay = Duration::from_millis(self.rust_settings.auto_update_delay_ms());
        self.auto_refresh.schedule(delay);
    }

    /// Whether an automatic refresh is scheduled and has not started yet.
    pub fn is_auto_refresh_pending(&self) -> bool {
        self.auto_refresh.is_pending()
    }

    pub fn vfs(&self) -> &Arc<Vfs> {
        &self.vfs
    }

    pub fn rust_settings(&self) -> &Arc<RustProjectSettingsService> {
        &self.rust_settings
    }

    pub fn notifications(&self) -> &Arc<dyn NotificationSink> {
        &self.notifications
    }

    pub fn cargo_event_service(&self) -> &Arc<CargoEventService> {
        &self.event_service
    }

    pub fn user_disabled_features_holder(&self) -> &UserDisabledFeaturesHolder {
        &self.user_disabled_features_holder
    }

    /// The toolchain of the project, see [`toolchain`].
    pub fn toolchain(&self) -> Option<Arc<dyn RsToolchainBase>> {
        toolchain(&self.rust_settings)
    }

    /// The directories of the opened project, where [`CargoProjectsService::suggest_manifests`]
    /// looks for manifests.
    pub fn set_content_roots(&self, content_roots: Vec<VfsPath>) {
        *self.content_roots.write() = content_roots;
    }

    /// The source, test and excluded folders set up by the last refresh.
    pub fn content_entries(&self) -> Vec<ContentEntry> {
        self.content_entries.read().clone()
    }

    pub fn set_proc_macro_expander_locator(&self, locator: Arc<ProcMacroExpanderLocator>) {
        *self.proc_macro_expander_locator.write() = Some(locator);
    }

    pub(crate) fn find_proc_macro_expander_path(
        &self,
        rustc_info: Option<&RustcInfo>,
    ) -> Option<Utf8PathBuf> {
        let sysroot = &rustc_info?.sysroot;
        let toolchain = self.toolchain()?;
        match self.proc_macro_expander_locator.read().clone() {
            Some(locator) => locator(&toolchain, sysroot),
            None => find_proc_macro_expander_executable_path(&*toolchain, sysroot),
        }
    }

    /// Records an automatic project discovery attempt, returning whether one was already made.
    pub(crate) fn take_project_discovery_attempt(&self) -> bool {
        self.project_discovery_attempted
            .swap(true, Ordering::Relaxed)
    }

    pub(crate) fn cargo_event_listeners(&self) -> Vec<Arc<dyn CargoEventListener>> {
        self.listeners.read().clone()
    }

    pub(crate) fn sync_event_sink(&self) -> SyncEventSink {
        let this = self.this.clone();
        Arc::new(move |event: &SyncEvent| {
            if let Some(service) = this.upgrade() {
                for listener in service.cargo_event_listeners() {
                    listener.on_sync_event(event);
                }
            }
        })
    }

    fn this(&self) -> Arc<CargoProjectsServiceImpl> {
        self.this
            .upgrade()
            .expect("invariant: the service is alive while its methods run")
    }

    fn directory_index(&self) -> Arc<LightDirectoryIndex<Arc<CargoProject>>> {
        let mut index = self.directory_index.lock();
        if let Some(index) = &*index {
            return index.clone();
        }
        let new_index = Arc::new(self.build_directory_index(&self.projects.current_state()));
        *index = Some(new_index.clone());
        new_index
    }

    fn build_directory_index(
        &self,
        projects: &[Arc<CargoProject>],
    ) -> LightDirectoryIndex<Arc<CargoProject>> {
        let mut builder = DirectoryIndexBuilder {
            vfs: &self.vfs,
            index: LightDirectoryIndex::default(),
            visited: FxHashSet::default(),
        };
        let mut low_priority = Vec::new();
        for cargo_project in projects {
            builder.put(cargo_project.root_dir(), cargo_project);
            for pkg in cargo_project
                .workspace()
                .into_iter()
                .flat_map(|it| it.packages())
            {
                if pkg.origin() == PackageOrigin::Workspace {
                    builder.put_package(&pkg, cargo_project);
                } else {
                    low_priority.push((pkg, cargo_project));
                }
            }
        }
        for (pkg, cargo_project) in low_priority {
            builder.put_package(&pkg, cargo_project);
        }
        builder.index
    }

    fn reset_directory_index(&self) {
        *self.directory_index.lock() = None;
    }

    fn publish_projects_updated(&self, projects: &[Arc<CargoProject>]) {
        self.package_index.cargo_projects_updated(projects);
        self.event_service.cargo_projects_updated(projects);
        for listener in self.cargo_event_listeners() {
            listener.cargo_projects_updated(self, projects);
        }
    }

    /// All modifications of the project model except for the low-level
    /// [`CargoProjectsServiceImpl::load_state`] go through this method: it makes sure that the
    /// listeners see fresh projects in [`CargoProjectsService::all_projects`].
    pub(crate) fn modify_projects(
        &self,
        updater: impl FnOnce(Vec<Arc<CargoProject>>) -> CargoProjectsFuture + Send + 'static,
    ) -> CargoProjectsFuture {
        let this = self.this.clone();
        let wrapped_updater = move |projects| {
            if let Some(service) = this.upgrade() {
                for listener in service.cargo_event_listeners() {
                    listener.on_refresh_started();
                }
            }
            updater(projects)
        };

        let result = CargoProjectsFuture::new();
        let this = self.this.clone();
        self.projects.update_async(wrapped_updater).when_complete({
            let result = result.clone();
            move |outcome| {
                let Some(service) = this.upgrade() else {
                    result.complete_exceptionally(FutureError::Cancelled);
                    return;
                };
                let status = match outcome {
                    Ok(projects) => {
                        if !projects.is_empty() {
                            service.check_rust_version(projects);
                        }
                        service.reset_directory_index();
                        service.publish_projects_updated(projects);
                        service.initialized.store(true, Ordering::Release);
                        CargoRefreshStatus::Success
                    }
                    Err(FutureError::Cancelled) => CargoRefreshStatus::Cancel,
                    Err(_) => CargoRefreshStatus::Failure,
                };
                for listener in service.cargo_event_listeners() {
                    listener.on_refresh_finished(status);
                }
                match outcome {
                    Ok(projects) => result.complete(projects.clone()),
                    Err(error) => result.complete_exceptionally(error.clone()),
                };
            }
        });
        result
    }

    fn modify_projects_lite(
        &self,
        f: impl FnOnce(Vec<Arc<CargoProject>>) -> Vec<Arc<CargoProject>> + Send + 'static,
    ) -> CargoProjectsFuture {
        let result = CargoProjectsFuture::new();
        let this = self.this.clone();
        self.projects.update_sync(f).when_complete({
            let result = result.clone();
            move |outcome| {
                let projects = match outcome {
                    Ok(projects) => projects,
                    Err(error) => {
                        result.complete_exceptionally(error.clone());
                        return;
                    }
                };
                if let Some(service) = this.upgrade() {
                    service.reset_directory_index();
                    service.publish_projects_updated(projects);
                    for listener in service.cargo_event_listeners() {
                        listener.drop_psi_caches();
                    }
                }
                result.complete(projects.clone());
            }
        });
        result
    }

    fn modify_project_features(
        &self,
        cargo_project: &CargoProject,
        action: impl FnOnce(&CargoWorkspace, &mut super::MutableUserDisabledFeatures) + Send + 'static,
    ) {
        let manifest = cargo_project.manifest().to_owned();
        self.modify_projects_lite(move |projects| {
            let mut matching = projects
                .iter()
                .enumerate()
                .filter(|(_, it)| it.manifest() == manifest);
            let (Some((index, old_project)), None) = (matching.next(), matching.next()) else {
                return projects;
            };
            let Some(workspace) = old_project.workspace() else {
                return projects;
            };
            let mut user_disabled_features = old_project.user_disabled_features().to_mutable();
            action(workspace, &mut user_disabled_features);

            let mut new_project = old_project.copy();
            new_project.user_disabled_features = user_disabled_features.into_immutable();
            let mut new_projects = projects.clone();
            new_projects[index] = Arc::new(new_project);
            new_projects
        });
    }

    fn check_rust_version(&self, projects: &[Arc<CargoProject>]) {
        let min_toolchain_version = projects
            .iter()
            .filter_map(|it| Some(&it.rustc_info()?.version.as_ref()?.semver))
            .min();
        match min_toolchain_version {
            Some(version) if *version < *MIN_SUPPORTED_TOOLCHAIN => {
                if !self
                    .is_legacy_rust_notification_showed
                    .swap(true, Ordering::Relaxed)
                {
                    let content = RsBundle::message(
                        "notification.content.rust.toolchain.no.longer.supported",
                        &[&version.to_string(), &MIN_SUPPORTED_TOOLCHAIN.to_string()],
                    );
                    self.notifications.notify(Notification::new(
                        "",
                        content,
                        NotificationSeverity::Warning,
                    ));
                }
            }
            _ => self
                .is_legacy_rust_notification_showed
                .store(false, Ordering::Relaxed),
        }
    }

    fn do_refresh(&self, projects: Vec<Arc<CargoProject>>) -> CargoProjectsFuture {
        self.do_refresh_only(projects, None)
    }

    /// Reloads `projects`, or only the projects with the manifests in `only` (and the projects
    /// that are not up to date), so that attaching a project doesn't reload the other ones.
    fn do_refresh_only(
        &self,
        projects: Vec<Arc<CargoProject>>,
        only: Option<FxHashSet<Utf8PathBuf>>,
    ) -> CargoProjectsFuture {
        let result = if projects.is_empty() {
            CargoProjectsFuture::completed(Vec::new())
        } else {
            let result = CargoProjectsFuture::new();
            let mut sync_task = CargoSyncTask::new(self.this(), projects, result.clone());
            if let Some(only) = only {
                sync_task = sync_task.with_only(only);
            }
            self.task_queue.run(Box::new(sync_task));
            result
        };

        let this = self.this.clone();
        then_apply(&result, move |updated_projects| {
            if let Some(service) = this.upgrade() {
                let entries = setup_project_roots(&service.vfs, &updated_projects);
                *service.content_entries.write() = entries;
            }
            updated_projects
        })
    }

    /// Creates a new, not yet synced project for `manifest`.
    pub fn new_project(&self, manifest: Utf8PathBuf) -> CargoProject {
        CargoProject::new(manifest, self.vfs.clone())
    }

    pub fn get_state(&self) -> CargoProjectsState {
        CargoProjectsState {
            cargo_projects: self
                .all_projects()
                .iter()
                .map(|it| system_independent_path(it.manifest().as_str()))
                .collect(),
        }
    }

    pub fn load_state(&self, state: CargoProjectsState) {
        let mut user_disabled_features_map = self
            .user_disabled_features_holder
            .take_loaded_user_disabled_features();
        let loaded: Vec<Arc<CargoProject>> = state
            .cargo_projects
            .into_iter()
            .map(|file| {
                let manifest = Utf8PathBuf::from(file);
                let mut project = self.new_project(manifest.clone());
                project.user_disabled_features = user_disabled_features_map
                    .remove(&manifest)
                    .unwrap_or_else(UserDisabledFeatures::empty);
                Arc::new(project)
            })
            .collect();

        // Use `update_sync` directly instead of `modify_projects` to avoid notifying listeners
        // while the project is being opened.
        let this = self.this.clone();
        self.projects
            .update_sync(move |_| loaded)
            .when_complete(move |_| {
                let disable_refresh = std::env::var(CARGO_DISABLE_PROJECT_REFRESH_ON_CREATION)
                    .is_ok_and(|it| it == "true");
                if !disable_refresh && let Some(service) = this.upgrade() {
                    service.refresh_all_projects();
                }
            });
    }

    /// Called instead of [`CargoProjectsServiceImpl::load_state`] if no projects were stored.
    pub fn no_state_loaded(&self) {
        // The toolchain is most likely not ready yet, so no project discovery happens here.
        self.initialized.store(true, Ordering::Release);
    }
}

impl Drop for CargoProjectsServiceImpl {
    fn drop(&mut self) {
        if let Some(id) = self.vfs_listener.lock().take() {
            self.vfs.unsubscribe(id);
        }
        if let Some(id) = self.settings_listener.lock().take() {
            self.rust_settings.unsubscribe(id);
        }
    }
}

impl fmt::Debug for CargoProjectsServiceImpl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "CargoProjectsService(projects = {:?})",
            self.all_projects()
        )
    }
}

struct DirectoryIndexBuilder<'a> {
    vfs: &'a Vfs,
    index: LightDirectoryIndex<Arc<CargoProject>>,
    visited: FxHashSet<VfsPath>,
}

impl DirectoryIndexBuilder<'_> {
    /// The first project registered for a directory wins.
    fn put(&mut self, file: Option<VfsPath>, cargo_project: &Arc<CargoProject>) {
        let Some(file) = file else {
            return;
        };
        if self.visited.insert(file.clone()) {
            self.index.put_info(Some(file), cargo_project.clone());
        }
    }

    fn put_package(&mut self, pkg: &Package, cargo_project: &Arc<CargoProject>) {
        self.put(Some(pkg.content_root()), cargo_project);
        self.put(pkg.out_dir(), cargo_project);
        for additional_root in pkg.additional_roots(self.vfs) {
            self.put(Some(additional_root), cargo_project);
        }
        for target in pkg.targets() {
            self.put(target.crate_root().parent(), cargo_project);
        }
    }
}

impl CargoProjectsService for CargoProjectsServiceImpl {
    fn all_projects(&self) -> Vec<Arc<CargoProject>> {
        self.projects.current_state()
    }

    fn has_at_least_one_valid_project(&self) -> bool {
        has_at_least_one_valid_project(&self.all_projects())
    }

    fn initialized(&self) -> bool {
        self.initialized.load(Ordering::Acquire)
    }

    fn find_project_for_file(&self, file: &VfsPath) -> Option<Arc<CargoProject>> {
        let index = self.directory_index();
        apply_with_symlink(file, |it| index.get_info_for_file(it).cloned())
    }

    fn find_package_for_file(&self, file: &VfsPath) -> Option<Package> {
        apply_with_symlink(file, |it| {
            self.package_index.find_package_for_file(self, it)
        })
    }

    fn attach_cargo_project(&self, manifest: &Utf8Path) -> bool {
        if is_existing_project(&self.all_projects(), manifest) {
            return false;
        }
        let this = self.this();
        let manifest = manifest.to_owned();
        self.modify_projects(move |projects| {
            if is_existing_project(&projects, &manifest) {
                return CargoProjectsFuture::completed(projects);
            }
            let mut projects = projects;
            projects.push(Arc::new(this.new_project(manifest.clone())));
            this.do_refresh_only(projects, Some(FxHashSet::from_iter([manifest])))
        });
        true
    }

    fn attach_cargo_projects(&self, manifests: &[Utf8PathBuf]) {
        let all_projects = self.all_projects();
        let manifests: Vec<Utf8PathBuf> = manifests
            .iter()
            .filter(|it| !is_existing_project(&all_projects, it))
            .cloned()
            .collect();
        if manifests.is_empty() {
            return;
        }
        let this = self.this();
        self.modify_projects(move |projects| {
            let new_manifests: Vec<Utf8PathBuf> = manifests
                .into_iter()
                .filter(|it| !is_existing_project(&projects, it))
                .collect();
            if new_manifests.is_empty() {
                return CargoProjectsFuture::completed(projects);
            }
            let mut projects = projects;
            projects.extend(
                new_manifests
                    .iter()
                    .map(|it| Arc::new(this.new_project(it.clone()))),
            );
            this.do_refresh_only(projects, Some(new_manifests.into_iter().collect()))
        });
    }

    fn detach_cargo_project(&self, cargo_project: &CargoProject) {
        let manifest = cargo_project.manifest().to_owned();
        self.modify_projects(move |projects| {
            CargoProjectsFuture::completed(
                projects
                    .into_iter()
                    .filter(|it| it.manifest() != manifest)
                    .collect(),
            )
        });
    }

    fn refresh_all_projects(&self) -> CargoProjectsFuture {
        let this = self.this();
        self.modify_projects(move |projects| this.do_refresh(projects))
    }

    fn discover_and_refresh(&self) -> CargoProjectsFuture {
        let Some(guess_manifest) = self.suggest_manifests().into_iter().next() else {
            return CargoProjectsFuture::completed(self.projects.current_state());
        };
        let this = self.this();
        self.modify_projects(move |projects| {
            if has_at_least_one_valid_project(&projects) {
                return CargoProjectsFuture::completed(projects);
            }
            let manifest = Utf8PathBuf::from(guess_manifest.as_str());
            let mut project = this.new_project(manifest);
            if !guess_manifest.is_local() {
                project.root_dir = guess_manifest.parent();
            }
            this.do_refresh(vec![Arc::new(project)])
        })
    }

    fn suggest_manifests(&self) -> Vec<VfsPath> {
        self.content_roots
            .read()
            .iter()
            .filter_map(|root| {
                self.vfs
                    .find_file(&root.join(CargoConstants::MANIFEST_FILE))
                    .map(|it| it.path())
            })
            .collect()
    }

    /// Modifies [`CargoProject::user_disabled_features`] (the features the user explicitly
    /// enabled or disabled), which eventually affects the feature state of the packages. [`CargoProject`]s are immutable, so a new project with the
    /// modified features replaces `cargo_project` in [`CargoProjectsService::all_projects`].
    fn modify_features(
        &self,
        cargo_project: &CargoProject,
        features: &FxHashSet<PackageFeature>,
        new_state: FeatureState,
    ) {
        let features: Vec<(PackageRoot, String)> = features
            .iter()
            .map(|it| (it.pkg.root_directory(), it.name.clone()))
            .collect();
        self.modify_project_features(cargo_project, move |workspace, user_disabled_features| {
            let packages_by_roots: FxHashMap<PackageRoot, Package> = workspace
                .packages()
                .map(|it| (it.root_directory(), it))
                .collect();
            let actual_features: FxHashSet<PackageFeature> = features
                .into_iter()
                .filter_map(|(root, name)| {
                    Some(PackageFeature::new(
                        packages_by_roots.get(&root)?.clone(),
                        name,
                    ))
                })
                .collect();
            // The user overrides are the difference between the desired state and the state
            // without overrides. Consider (`[x]` is enabled by default, `[d]` is disabled by
            // the user, `[ ]` is disabled because of a dependency on a `[d]` feature):
            //
            // [x] f1 = ["f3"]
            // [x] f2 = ["f3"]
            // [x] f3 = []
            //
            // A user disables `f3`, which disables `f1` and `f2` too:
            // [d] f1 = ["f3"]
            // [d] f2 = ["f3"]
            // [d] f3 = []
            //
            // Then the user enables `f1`:
            // [x] f1 = ["f3"]
            // [d] f2 = ["f3"]
            // [x] f3 = []
            // Enabling `f1` enables `f3`, which must not enable `f2`, so `f2` stays overridden.
            let desired_state =
                workspace
                    .feature_graph()
                    .apply_to(&workspace.current_feature_state(), |view| match new_state {
                        FeatureState::Enabled => view.enable_all(&actual_features),
                        FeatureState::Disabled => view.disable_all(&actual_features),
                    });
            let baseline_state = workspace.baseline_feature_state();
            for (feature, state) in desired_state {
                if feature.pkg.origin() != PackageOrigin::Workspace {
                    continue;
                }
                if baseline_state.get(&feature) == Some(&state) {
                    user_disabled_features.reset_feature_state(&feature);
                } else {
                    user_disabled_features.set_feature_state(&feature, state);
                }
            }
        });
    }

    fn reset_features(&self, cargo_project: &CargoProject, packages: &[Package]) {
        let roots: Vec<PackageRoot> = packages.iter().map(Package::root_directory).collect();
        self.modify_project_features(cargo_project, move |_, user_disabled_features| {
            if roots.is_empty() {
                *user_disabled_features = Default::default();
                return;
            }
            for root in &roots {
                user_disabled_features.reset_package(root);
            }
        });
    }

    fn subscribe(&self, listener: Arc<dyn CargoEventListener>) {
        self.listeners.write().push(listener);
    }
}

impl CargoProjectContext for CargoProjectsServiceImpl {
    /// The only project, or the project containing the `--manifest-path` or the working
    /// directory.
    fn find_cargo_project(
        &self,
        additional_args: &[String],
        working_directory: Option<&Utf8Path>,
    ) -> Option<CargoProjectInfo> {
        let cargo_project = find_cargo_project(self, additional_args, working_directory)?;
        Some(CargoProjectInfo {
            workspace: cargo_project.workspace().cloned(),
            rustc_version: cargo_project.rustc_info().and_then(|it| it.version.clone()),
        })
    }

    fn use_offline(&self) -> bool {
        self.rust_settings.use_offline()
    }
}

fn find_cargo_project(
    service: &CargoProjectsServiceImpl,
    additional_args: &[String],
    working_directory: Option<&Utf8Path>,
) -> Option<Arc<CargoProject>> {
    let all_projects = service.all_projects();
    if let [single] = all_projects.as_slice() {
        return Some(single.clone());
    }
    let manifest_path = additional_args
        .iter()
        .position(|it| it == "--manifest-path")
        .and_then(|index| additional_args.get(index + 1))
        .map(Utf8Path::new);
    manifest_path
        .and_then(Utf8Path::parent)
        .into_iter()
        .chain(working_directory)
        .find_map(|dir| {
            let file = service.vfs.find_file(&VfsPath::new_local(dir))?.path();
            service.find_project_for_file(&file)
        })
}

impl CargoProject {
    /// Sets the directory of the project, e.g. an in-memory directory in tests.
    pub fn set_root_dir(&mut self, dir: VfsPath) {
        self.root_dir = Some(dir);
    }

    /// Checks whether the project is <https://github.com/rust-lang/rust>.
    pub fn does_project_looks_like_rustc(&self) -> bool {
        let Some(workspace) = &self.raw_workspace else {
            return false;
        };
        // "rustc" package was renamed to "rustc_middle" in https://github.com/rust-lang/rust/pull/70536
        // so starting with rustc 1.42 a stable way to identify it is to try to find any of some
        // possible packages
        let possible_packages = ["rustc", "rustc_middle", "rustc_typeck"];
        workspace
            .find_package_by_name(AutoInjectedCrates::STD, None)
            .is_some()
            && workspace
                .find_package_by_name(AutoInjectedCrates::CORE, None)
                .is_some()
            && possible_packages
                .iter()
                .any(|it| workspace.find_package_by_name(it, None).is_some())
    }

    pub fn with_stdlib(&self, result: TaskResult<Arc<StandardLibrary>>) -> CargoProject {
        let mut project = self.copy();
        match result {
            TaskResult::Ok(stdlib) => {
                project.stdlib = Some(stdlib);
                project.stdlib_status = UpdateStatus::UpToDate;
            }
            TaskResult::Err { reason, .. } => {
                project.stdlib_status = UpdateStatus::UpdateFailed(reason);
            }
        }
        project
    }

    pub fn with_workspace(&self, result: TaskResult<CargoWorkspace>) -> CargoProject {
        let mut project = self.copy();
        match result {
            TaskResult::Ok(workspace) => {
                let packages: Vec<Package> = workspace.packages().collect();
                project.user_disabled_features = self.user_disabled_features.retain(&packages);
                project.raw_workspace = Some(workspace);
                project.workspace_status = UpdateStatus::UpToDate;
            }
            TaskResult::Err { reason, message } => {
                let reason = match message.as_deref().and_then(cargo_error_cause) {
                    Some(cause) => format!("{reason}: {cause}"),
                    None => reason,
                };
                project.workspace_status = UpdateStatus::UpdateFailed(reason);
            }
        }
        project
    }

    /// The workspace members that `cargo metadata --no-deps` reported after `cargo metadata`
    /// failed with `reason` and `message`: the project is analyzed without its dependencies,
    /// and its update failed.
    pub fn with_workspace_members_only(
        &self,
        workspace: CargoWorkspace,
        reason: String,
        message: Option<String>,
    ) -> CargoProject {
        let mut project = self.with_workspace(TaskResult::Ok(workspace));
        let reason = match message.as_deref().and_then(cargo_error_cause) {
            Some(cause) => format!("{reason}: {cause}"),
            None => reason,
        };
        project.workspace_status = UpdateStatus::UpdateFailed(format!(
            "{reason} (analyzing the workspace members without their dependencies)"
        ));
        project
    }

    pub fn with_rustc_info(&self, result: TaskResult<RustcInfo>) -> CargoProject {
        let mut project = self.copy();
        match result {
            TaskResult::Ok(rustc_info) => {
                project.rustc_info = Some(rustc_info);
                project.rustc_info_status = UpdateStatus::UpToDate;
            }
            TaskResult::Err { reason, .. } => {
                project.rustc_info_status = UpdateStatus::UpdateFailed(reason);
            }
        }
        project
    }

    /// Whether the manifest of the project exists.
    pub(crate) fn manifest_exists(&self) -> bool {
        let manifest = match &self.root_dir {
            Some(root_dir) => root_dir.join(CargoConstants::MANIFEST_FILE),
            None => VfsPath::new_local(&self.manifest),
        };
        self.vfs.find_file(&manifest).is_some()
    }
}

pub trait CargoProjectImplExt {
    fn all_packages(&self) -> Vec<Package>;

    fn all_targets(&self) -> Vec<Target>;
}

impl<T: CargoProjectsService + ?Sized> CargoProjectImplExt for T {
    fn all_packages(&self) -> Vec<Package> {
        self.all_projects()
            .iter()
            .filter_map(|it| it.workspace())
            .flat_map(|it| it.packages())
            .collect()
    }

    fn all_targets(&self) -> Vec<Target> {
        self.all_packages()
            .iter()
            .flat_map(|it| it.targets())
            .collect()
    }
}

fn apply_with_symlink<T>(file: &VfsPath, mut f: impl FnMut(&VfsPath) -> Option<T>) -> Option<T> {
    match file.as_local() {
        Some(local) => local.as_std_path().apply_with_symlink(|path: &Path| {
            let path = Utf8Path::from_path(path)?;
            f(&VfsPath::new_local(path))
        }),
        None => f(file),
    }
}

fn has_at_least_one_valid_project(projects: &[Arc<CargoProject>]) -> bool {
    projects.iter().any(|it| it.manifest_exists())
}

/// Keep in sync with `deduplicate_projects`.
/// The root cause in the error output of Cargo: the last `Caused by:` entry, or else the first
/// `error:` line.
fn cargo_error_cause(output: &str) -> Option<String> {
    let lines: Vec<&str> = output
        .lines()
        .map(|line| {
            let line = line.trim();
            line.strip_prefix("stderr : ").unwrap_or(line)
        })
        .collect();
    let cause = match lines.iter().rposition(|line| *line == "Caused by:") {
        Some(index) => lines[index + 1..].iter().find(|line| !line.is_empty()),
        None => lines.iter().find(|line| line.starts_with("error:")),
    }?;
    let cause = cause.strip_prefix("error:").unwrap_or(cause).trim();
    (!cause.is_empty()).then(|| cause.chars().take(300).collect())
}

fn is_existing_project(projects: &[Arc<CargoProject>], manifest: &Utf8Path) -> bool {
    if projects.iter().any(|it| it.manifest() == manifest) {
        return true;
    }
    let Some(manifest_parent) = manifest.parent() else {
        return false;
    };
    projects
        .iter()
        .filter_map(|it| it.workspace())
        .flat_map(|it| it.packages())
        .filter(|it| it.origin() == PackageOrigin::Workspace)
        .any(|it| it.root_directory() == manifest_parent)
}

/// Marks the source, test and target folders of the Cargo projects.
fn setup_project_roots(vfs: &Vfs, cargo_projects: &[Arc<CargoProject>]) -> Vec<ContentEntry> {
    let mut entries: IndexMap<VfsPath, ContentEntry> = IndexMap::new();
    for cargo_project in cargo_projects {
        if let Some(workspace_root) = cargo_project
            .workspace_root_dir()
            .filter(|it| vfs.find_file(it).is_some())
        {
            ContentEntryWrapper::new(content_entry_for(&mut entries, &workspace_root))
                .add_exclude_folder(workspace_root.join(ProjectLayout::TARGET));
            if cargo_project.does_project_looks_like_rustc() {
                ContentEntryWrapper::new(content_entry_for(&mut entries, &workspace_root))
                    .add_exclude_folder(workspace_root.join("build"));
            }
        }

        let workspace_packages = cargo_project
            .workspace()
            .into_iter()
            .flat_map(|it| it.packages())
            .filter(|it| it.origin() == PackageOrigin::Workspace);
        for pkg in workspace_packages {
            if let Some(content_root) = vfs.find_file(&pkg.content_root()).map(|it| it.path()) {
                content_entry_for(&mut entries, &content_root).setup(vfs, &content_root);
            }
        }
    }
    entries.into_values().collect()
}

/// The entry of the content root containing `root`.
fn content_entry_for<'a>(
    entries: &'a mut IndexMap<VfsPath, ContentEntry>,
    root: &VfsPath,
) -> &'a mut ContentEntry {
    let key = entries
        .keys()
        .find(|it| root.starts_with(it))
        .cloned()
        .unwrap_or_else(|| root.clone());
    entries
        .entry(key)
        .or_insert_with_key(|key| ContentEntry::new(key.clone()))
}

/// Maps the value of `future` with `f` once it completes.
fn then_apply<T, U>(
    future: &CompletableFuture<T>,
    f: impl FnOnce(T) -> U + Send + 'static,
) -> CompletableFuture<U>
where
    T: Clone + Send + Sync + 'static,
    U: Clone + Send + Sync + 'static,
{
    let result = CompletableFuture::new();
    future.when_complete({
        let result = result.clone();
        move |outcome| match outcome {
            Ok(value) => {
                result.complete(f(value.clone()));
            }
            Err(error) => {
                result.complete_exceptionally(error.clone());
            }
        }
    });
    result
}

#[cfg(test)]
mod tests {
    use super::cargo_error_cause;

    #[test]
    fn cargo_error_causes() {
        let output = "error: failed to load manifest for workspace member `/w/crates/a`\n\
            referenced via `crates/*` by workspace at `/w/Cargo.toml`\n\n\
            Caused by:\n  failed to parse manifest at `/w/crates/a/Cargo.toml`\n\n\
            Caused by:\n  library target names cannot contain hyphens: a-b\n";
        assert_eq!(
            cargo_error_cause(output).as_deref(),
            Some("library target names cannot contain hyphens: a-b")
        );
        assert_eq!(
            cargo_error_cause("warning: x\nerror: no matching package named `foo` found\n")
                .as_deref(),
            Some("no matching package named `foo` found")
        );
        assert_eq!(cargo_error_cause("something else"), None);
        let output = "Execution failed (exit code 101).\n\
            cargo metadata --verbose --format-version 1\n\
            stdout : \n\
            stderr : error: no matching package named `member` found\n\
            location searched: /w/member\n";
        assert_eq!(
            cargo_error_cause(output).as_deref(),
            Some("no matching package named `member` found")
        );
    }
}
