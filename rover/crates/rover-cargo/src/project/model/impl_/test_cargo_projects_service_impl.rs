//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/project/model/impl/TestCargoProjectsServiceImpl.kt

use std::ops::Deref;
use std::sync::Arc;
use std::time::Duration;

use camino::Utf8PathBuf;
use rover_base::notifications::NotificationSink;
use rover_base::task_queue::RsProjectTaskQueueService;
use rover_base::vfs::{Vfs, VfsPath};
use rustc_hash::FxHashMap;

use crate::cargo::{CargoConstants, CfgOptions};
use crate::project::model::{
    CargoProject, CargoProjectsFuture, CargoProjectsService, RustcInfo, UpdateStatus,
};
use crate::project::settings::RustProjectSettingsService;
use crate::project::workspace::{CargoWorkspace, Edition, FeatureDep, PackageFeature};
use crate::toolchain::impl_::RustcVersion;

use super::{CargoProjectsServiceImpl, UserDisabledFeatures};

const TIMEOUT: Duration = Duration::from_secs(60);

/// The edition of test projects: `DEFAULT_EDITION_FOR_TESTS` from the environment, or 2021.
pub fn default_edition_for_tests() -> Edition {
    let Ok(edition) = std::env::var("DEFAULT_EDITION_FOR_TESTS") else {
        return Edition::Edition2021;
    };
    Edition::ALL
        .into_iter()
        .find(|it| it.presentation() == edition)
        .unwrap_or_else(|| panic!("unknown DEFAULT_EDITION_FOR_TESTS `{edition}`"))
}

/// Restores a test project modification when dropped.
#[must_use = "the modification is reverted when the guard is dropped"]
pub struct RestoreOnDrop {
    restore: Option<Box<dyn FnOnce() + Send>>,
}

impl RestoreOnDrop {
    fn new(restore: impl FnOnce() + Send + 'static) -> RestoreOnDrop {
        RestoreOnDrop {
            restore: Some(Box::new(restore)),
        }
    }

    fn noop() -> RestoreOnDrop {
        RestoreOnDrop { restore: None }
    }
}

impl Drop for RestoreOnDrop {
    fn drop(&mut self) {
        if let Some(restore) = self.restore.take() {
            restore();
        }
    }
}

/// A [`CargoProjectsServiceImpl`] whose projects are set up directly by tests.
pub struct TestCargoProjectsServiceImpl {
    service: Arc<CargoProjectsServiceImpl>,
}

impl Deref for TestCargoProjectsServiceImpl {
    type Target = CargoProjectsServiceImpl;

    fn deref(&self) -> &CargoProjectsServiceImpl {
        &self.service
    }
}

impl TestCargoProjectsServiceImpl {
    pub fn new(
        vfs: Arc<Vfs>,
        rust_settings: Arc<RustProjectSettingsService>,
        task_queue: Arc<RsProjectTaskQueueService>,
        notifications: Arc<dyn NotificationSink>,
    ) -> TestCargoProjectsServiceImpl {
        TestCargoProjectsServiceImpl {
            service: CargoProjectsServiceImpl::new(vfs, rust_settings, task_queue, notifications),
        }
    }

    pub fn service(&self) -> &Arc<CargoProjectsServiceImpl> {
        &self.service
    }

    /// Replaces all projects with a project rooted at `root_dir` with the workspace `ws`.
    pub fn create_test_project(
        &self,
        root_dir: &VfsPath,
        ws: CargoWorkspace,
        rustc_info: Option<RustcInfo>,
    ) {
        let manifest = Utf8PathBuf::from(root_dir.as_str()).join(CargoConstants::MANIFEST_FILE);
        let mut test_project = self.new_project(manifest);
        test_project.raw_workspace = Some(ws);
        test_project.workspace_status = UpdateStatus::UpToDate;
        test_project.rustc_info_status = if rustc_info.is_some() {
            UpdateStatus::UpToDate
        } else {
            UpdateStatus::NeedsUpdate
        };
        test_project.proc_macro_expander_path =
            self.find_proc_macro_expander_path(rustc_info.as_ref());
        test_project.rustc_info = rustc_info;
        test_project.set_root_dir(root_dir.clone());
        let test_project = Arc::new(test_project);
        self.modify_projects_sync(move |_| vec![test_project]);
    }

    pub fn remove_all_projects(&self) {
        self.modify_projects_sync(|_| Vec::new());
    }

    pub fn set_rustc_version(&self, rustc_version: RustcVersion) -> RestoreOnDrop {
        let old_values: FxHashMap<Utf8PathBuf, Option<RustcInfo>> = self
            .all_projects()
            .iter()
            .map(|it| (it.manifest().to_owned(), it.rustc_info().cloned()))
            .collect();

        let service = self.service.clone();
        modify_projects_sync(&service, move |projects| {
            projects
                .iter()
                .map(|it| {
                    let old_rustc_info = it
                        .rustc_info()
                        .cloned()
                        .unwrap_or_else(|| RustcInfo::new("", None));
                    let rustc_info = RustcInfo {
                        version: Some(rustc_version.clone()),
                        ..old_rustc_info
                    };
                    with_rustc_info(it, Some(rustc_info))
                })
                .collect()
        });

        RestoreOnDrop::new(move || {
            modify_projects_sync(&service, move |projects| {
                projects
                    .iter()
                    .map(|it| {
                        let old_rustc_info = old_values.get(it.manifest()).cloned().flatten();
                        with_rustc_info(it, old_rustc_info)
                    })
                    .collect()
            });
        })
    }

    pub fn set_edition(&self, edition: Edition) -> RestoreOnDrop {
        if edition == default_edition_for_tests() {
            return RestoreOnDrop::noop();
        }
        set_edition_inner(&self.service, edition);
        let service = self.service.clone();
        RestoreOnDrop::new(move || set_edition_inner(&service, default_edition_for_tests()))
    }

    pub fn with_edition<R>(&self, edition: Edition, action: impl FnOnce() -> R) -> R {
        if edition == default_edition_for_tests() {
            return action();
        }
        set_edition_inner(&self.service, edition);
        let _restore = RestoreOnDrop::new({
            let service = self.service.clone();
            move || set_edition_inner(&service, default_edition_for_tests())
        });
        action()
    }

    pub fn set_cfg_options(&self, cfg_options: CfgOptions) -> RestoreOnDrop {
        set_cfg_options_inner(&self.service, cfg_options);
        let service = self.service.clone();
        RestoreOnDrop::new(move || set_cfg_options_inner(&service, CfgOptions::default()))
    }

    pub fn set_cargo_features(
        &self,
        features: FxHashMap<PackageFeature, Vec<FeatureDep>>,
    ) -> RestoreOnDrop {
        set_cargo_features_inner(&self.service, features);
        let service = self.service.clone();
        RestoreOnDrop::new(move || set_cargo_features_inner(&service, FxHashMap::default()))
    }

    fn modify_projects_sync(
        &self,
        f: impl FnOnce(Vec<Arc<CargoProject>>) -> Vec<Arc<CargoProject>> + Send + 'static,
    ) {
        modify_projects_sync(&self.service, f);
    }

    pub fn discover_and_refresh_sync(&self) -> Vec<Arc<CargoProject>> {
        wait(self.discover_and_refresh())
    }

    pub fn refresh_all_projects_sync(&self) -> Vec<Arc<CargoProject>> {
        wait(self.refresh_all_projects())
    }
}

fn wait(future: CargoProjectsFuture) -> Vec<Arc<CargoProject>> {
    future
        .get_timeout(TIMEOUT)
        .unwrap_or_else(|error| panic!("Failed to refresh a test Cargo project: {error}"))
}

fn modify_projects_sync(
    service: &CargoProjectsServiceImpl,
    f: impl FnOnce(Vec<Arc<CargoProject>>) -> Vec<Arc<CargoProject>> + Send + 'static,
) {
    wait(service.modify_projects(move |projects| CargoProjectsFuture::completed(f(projects))));
}

fn with_rustc_info(project: &CargoProject, rustc_info: Option<RustcInfo>) -> Arc<CargoProject> {
    let mut project = project.copy();
    project.rustc_info = rustc_info;
    project.rustc_info_status = UpdateStatus::UpToDate;
    Arc::new(project)
}

fn with_raw_workspace(
    project: &CargoProject,
    update: impl FnOnce(&CargoWorkspace) -> CargoWorkspace,
) -> CargoProject {
    let raw_workspace = project.workspace().map(update);
    let mut project = project.copy();
    project.raw_workspace = raw_workspace;
    project
}

fn set_edition_inner(service: &Arc<CargoProjectsServiceImpl>, edition: Edition) {
    modify_projects_sync(service, move |projects| {
        projects
            .iter()
            .map(|it| Arc::new(with_raw_workspace(it, |ws| ws.with_edition(edition))))
            .collect()
    });
    for listener in service.cargo_event_listeners() {
        listener.inc_rust_structure_modification_count();
    }
}

fn set_cfg_options_inner(service: &CargoProjectsServiceImpl, cfg_options: CfgOptions) {
    modify_projects_sync(service, move |projects| {
        projects
            .iter()
            .map(|it| {
                Arc::new(with_raw_workspace(it, |ws| {
                    ws.with_cfg_options(cfg_options.clone())
                }))
            })
            .collect()
    });
}

fn set_cargo_features_inner(
    service: &CargoProjectsServiceImpl,
    features: FxHashMap<PackageFeature, Vec<FeatureDep>>,
) {
    modify_projects_sync(service, move |projects| {
        projects
            .iter()
            .map(|it| {
                let mut project =
                    with_raw_workspace(it, |ws| ws.with_cargo_features(features.clone()));
                project.user_disabled_features = UserDisabledFeatures::empty();
                Arc::new(project)
            })
            .collect()
    });
}

#[cfg(test)]
mod tests {
    use parking_lot::Mutex;
    use rover_base::notifications::RecordingNotificationSink;
    use rustc_hash::FxHashSet;
    use semver::Version;

    use super::*;
    use camino::Utf8Path;

    use crate::cargo::CargoConfig;
    use crate::project::model::impl_::{
        CargoProjectFeaturesState, CargoProjectImplExt, CargoProjectsState,
        CargoSettingsFilesService, PackageFeaturesState, SettingFileType, SyncEvent, SyncResult,
        UserDisabledFeaturesState,
    };
    use crate::project::model::{CargoEventListener, CargoProjectServiceExt, CargoRefreshStatus};
    use crate::project::workspace::cargo_workspace::tests::{lib, package, target};
    use crate::project::workspace::{
        CargoWorkspaceData, CargoWorkspaceDataPackage, FeatureSource, FeatureState, PackageOrigin,
        TargetKind,
    };
    use crate::toolchain::RustChannel;

    #[derive(Debug, Clone, PartialEq, Eq)]
    enum Event {
        RefreshStarted,
        ProjectsUpdated(Vec<String>),
        RefreshFinished(CargoRefreshStatus),
        DropPsiCaches,
        IncRustStructure,
        SyncFinished(SyncResult),
    }

    #[derive(Default)]
    struct RecordingListener {
        events: Mutex<Vec<Event>>,
    }

    impl RecordingListener {
        fn take(&self) -> Vec<Event> {
            std::mem::take(&mut self.events.lock())
        }
    }

    impl CargoEventListener for RecordingListener {
        fn cargo_projects_updated(
            &self,
            service: &dyn CargoProjectsService,
            projects: &[Arc<CargoProject>],
        ) {
            assert_eq!(service.all_projects().len(), projects.len());
            self.events.lock().push(Event::ProjectsUpdated(
                projects
                    .iter()
                    .map(|it| it.manifest().to_string())
                    .collect(),
            ));
        }

        fn on_refresh_started(&self) {
            self.events.lock().push(Event::RefreshStarted);
        }

        fn on_refresh_finished(&self, status: CargoRefreshStatus) {
            self.events.lock().push(Event::RefreshFinished(status));
        }

        fn on_sync_event(&self, event: &SyncEvent) {
            if let SyncEvent::Finished { result, .. } = event {
                self.events.lock().push(Event::SyncFinished(result.clone()));
            }
        }

        fn drop_psi_caches(&self) {
            self.events.lock().push(Event::DropPsiCaches);
        }

        fn inc_rust_structure_modification_count(&self) {
            self.events.lock().push(Event::IncRustStructure);
        }
    }

    struct Fixture {
        vfs: Arc<Vfs>,
        settings: Arc<RustProjectSettingsService>,
        service: TestCargoProjectsServiceImpl,
        listener: Arc<RecordingListener>,
        notifications: Arc<RecordingNotificationSink>,
    }

    /// Files are written before the service is created, so that the Cargo.toml watcher does
    /// not trigger refreshes.
    fn fixture() -> Fixture {
        let vfs = Arc::new(Vfs::new());
        for file in [
            "Cargo.toml",
            "lib.rs",
            "bin/main.rs",
            "tests/it.rs",
            "build.rs",
        ] {
            vfs.write_file(&VfsPath::new_memory(&format!("/src/{file}")), "")
                .unwrap();
        }
        vfs.write_file(&VfsPath::new_memory("/dep/lib.rs"), "")
            .unwrap();
        let notifications = Arc::new(RecordingNotificationSink::default());
        let settings = Arc::new(RustProjectSettingsService::default());
        let service = TestCargoProjectsServiceImpl::new(
            vfs.clone(),
            settings.clone(),
            Arc::new(RsProjectTaskQueueService::default()),
            notifications.clone(),
        );
        let listener = Arc::new(RecordingListener::default());
        service.subscribe(listener.clone());
        Fixture {
            vfs,
            settings,
            service,
            listener,
            notifications,
        }
    }

    fn test_package(features: &[(&str, &[&str])]) -> CargoWorkspaceDataPackage {
        CargoWorkspaceDataPackage {
            content_root_url: "memory:///src".to_owned(),
            out_dir_url: Some("memory:///target/out".to_owned()),
            ..package(
                "test-package",
                PackageOrigin::Workspace,
                vec![
                    lib("src", "lib"),
                    target("src/bin", "main", TargetKind::Bin),
                ],
                features,
            )
        }
    }

    fn workspace(features: &[(&str, &[&str])]) -> CargoWorkspace {
        let data = CargoWorkspaceData {
            packages: vec![
                test_package(features),
                package(
                    "dep",
                    PackageOrigin::Dependency,
                    vec![lib("dep", "lib")],
                    &[],
                ),
            ],
            ..CargoWorkspaceData::default()
        };
        CargoWorkspace::deserialize(
            Utf8PathBuf::from("/src/Cargo.toml"),
            &data,
            CfgOptions::default(),
            CargoConfig::default(),
        )
    }

    fn create_project(fixture: &Fixture, features: &[(&str, &[&str])]) {
        fixture.service.create_test_project(
            &VfsPath::new_memory("/src"),
            workspace(features),
            None,
        );
    }

    fn project(fixture: &Fixture) -> Arc<CargoProject> {
        let projects = fixture.service.all_projects();
        assert_eq!(projects.len(), 1);
        projects[0].clone()
    }

    fn rustc_version(version: &str) -> RustcVersion {
        RustcVersion::new(
            Version::parse(version).unwrap(),
            "x86_64-unknown-linux-gnu",
            RustChannel::Stable,
        )
    }

    #[test]
    fn create_test_project() {
        let fixture = fixture();
        assert!(!fixture.service.initialized());
        create_project(&fixture, &[]);
        assert!(fixture.service.initialized());

        let project = project(&fixture);
        assert_eq!(project.manifest(), "/src/Cargo.toml");
        assert_eq!(project.working_directory(), "/src");
        assert_eq!(project.root_dir(), Some(VfsPath::new_memory("/src")));
        assert_eq!(project.presentable_name(), "test-package");
        assert_eq!(project.merged_status(), UpdateStatus::NeedsUpdate);
        assert_eq!(*project.workspace_status(), UpdateStatus::UpToDate);
        assert!(fixture.service.has_at_least_one_valid_project());
        assert_eq!(fixture.service.all_packages().len(), 2);
        assert_eq!(fixture.service.all_targets().len(), 3);
        assert_eq!(
            fixture.listener.take(),
            [
                Event::RefreshStarted,
                Event::ProjectsUpdated(vec!["/src/Cargo.toml".to_owned()]),
                Event::RefreshFinished(CargoRefreshStatus::Success),
            ]
        );

        fixture.service.remove_all_projects();
        assert!(fixture.service.all_projects().is_empty());
        assert!(!fixture.service.has_at_least_one_valid_project());
    }

    #[test]
    fn find_project_and_package_for_file() {
        let fixture = fixture();
        create_project(&fixture, &[]);
        let project = project(&fixture);

        let found = fixture
            .service
            .find_project_for_file(&VfsPath::new_memory("/src/bin/main.rs"))
            .unwrap();
        assert!(Arc::ptr_eq(&found, &project));
        assert!(
            fixture
                .service
                .find_project_for_file(&VfsPath::new_memory("/elsewhere/main.rs"))
                .is_none()
        );

        let package_name = |path: &str| {
            fixture
                .service
                .find_package_for_file(&VfsPath::new_memory(path))
                .map(|it| it.name().to_owned())
        };
        assert_eq!(package_name("/src/lib.rs").as_deref(), Some("test-package"));
        assert_eq!(
            package_name("/src/bin/main.rs").as_deref(),
            Some("test-package")
        );
        assert_eq!(package_name("/dep/lib.rs").as_deref(), Some("dep"));
        assert_eq!(
            package_name("/target/out/generated.rs").as_deref(),
            Some("test-package")
        );
        assert_eq!(package_name("/unknown/lib.rs"), None);

        assert!(
            fixture
                .service
                .is_generated_file(&VfsPath::new_memory("/target/out/generated.rs"))
        );
        assert!(
            !fixture
                .service
                .is_generated_file(&VfsPath::new_memory("/src/lib.rs"))
        );

        fixture.service.remove_all_projects();
        assert_eq!(package_name("/src/lib.rs"), None);
    }

    #[test]
    fn set_edition_and_restore() {
        let fixture = fixture();
        create_project(&fixture, &[]);
        fixture.listener.take();
        let edition = |fixture: &Fixture| {
            project(fixture)
                .workspace()
                .unwrap()
                .find_package_by_name("test-package", None)
                .unwrap()
                .edition()
        };
        assert_eq!(edition(&fixture), Edition::Edition2021);

        let guard = fixture.service.set_edition(Edition::Edition2015);
        assert_eq!(edition(&fixture), Edition::Edition2015);
        assert!(fixture.listener.take().contains(&Event::IncRustStructure));
        drop(guard);
        assert_eq!(edition(&fixture), Edition::Edition2021);

        let inner = fixture
            .service
            .with_edition(Edition::Edition2018, || edition(&fixture));
        assert_eq!(inner, Edition::Edition2018);
        assert_eq!(edition(&fixture), Edition::Edition2021);

        let _noop = fixture.service.set_edition(Edition::Edition2021);
        assert_eq!(edition(&fixture), Edition::Edition2021);
    }

    #[test]
    fn set_cfg_options_and_rustc_version() {
        let fixture = fixture();
        create_project(&fixture, &[]);
        let cfg_options = CfgOptions::parse(&["unix", "feature=\"x\""]);
        {
            let _guard = fixture.service.set_cfg_options(cfg_options.clone());
            assert_eq!(
                project(&fixture).workspace().unwrap().cfg_options(),
                &cfg_options
            );
        }
        assert_eq!(
            project(&fixture).workspace().unwrap().cfg_options(),
            &CfgOptions::default()
        );

        {
            let _guard = fixture.service.set_rustc_version(rustc_version("1.70.0"));
            let project = project(&fixture);
            let rustc_info = project.rustc_info().unwrap();
            assert_eq!(rustc_info.version, Some(rustc_version("1.70.0")));
            assert_eq!(rustc_info.sysroot, "");
            assert_eq!(*project.rustc_info_status(), UpdateStatus::UpToDate);
        }
        assert!(project(&fixture).rustc_info().is_none());
        assert!(fixture.notifications.take().is_empty());
    }

    #[test]
    fn legacy_toolchain_notification() {
        let fixture = fixture();
        create_project(&fixture, &[]);
        let _guard = fixture.service.set_rustc_version(rustc_version("1.40.0"));
        let notifications = fixture.notifications.take();
        assert_eq!(notifications.len(), 1);
        assert!(notifications[0].content.contains("1.40.0"));
        fixture.service.refresh_all_projects_sync();
        assert!(fixture.notifications.take().is_empty());
    }

    fn disabled_features(fixture: &Fixture) -> Vec<String> {
        let mut features: Vec<String> = project(fixture)
            .user_disabled_features()
            .pkg_root_to_disabled_features()
            .values()
            .flatten()
            .cloned()
            .collect();
        features.sort();
        features
    }

    fn modify_feature(fixture: &Fixture, name: &str, state: FeatureState) {
        let project = project(fixture);
        let pkg = project
            .workspace()
            .unwrap()
            .find_package_by_name("test-package", None)
            .unwrap();
        let features = FxHashSet::from_iter([PackageFeature::new(pkg, name)]);
        fixture.service.modify_features(&project, &features, state);
    }

    #[test]
    fn modify_dependent_features() {
        let fixture = fixture();
        create_project(&fixture, &[]);
        let pkg = project(&fixture)
            .workspace()
            .unwrap()
            .find_package_by_name("test-package", None)
            .unwrap();
        let features = FxHashMap::from_iter([
            (
                PackageFeature::new(pkg.clone(), "foo"),
                vec!["dep".to_owned()],
            ),
            (
                PackageFeature::new(pkg.clone(), "bar"),
                vec!["dep".to_owned()],
            ),
            (PackageFeature::new(pkg, "dep"), vec![]),
        ]);
        let _guard = fixture.service.set_cargo_features(features);
        fixture.listener.take();

        modify_feature(&fixture, "dep", FeatureState::Disabled);
        assert_eq!(disabled_features(&fixture), ["bar", "dep", "foo"]);
        assert_eq!(
            fixture.listener.take(),
            [
                Event::ProjectsUpdated(vec!["/src/Cargo.toml".to_owned()]),
                Event::DropPsiCaches,
            ]
        );

        // Enabling `foo` enables `dep`, but `bar` must stay disabled.
        modify_feature(&fixture, "foo", FeatureState::Enabled);
        assert_eq!(disabled_features(&fixture), ["bar"]);
        modify_feature(&fixture, "bar", FeatureState::Enabled);
        assert!(disabled_features(&fixture).is_empty());
        modify_feature(&fixture, "foo", FeatureState::Disabled);
        assert_eq!(disabled_features(&fixture), ["foo"]);
    }

    fn feature_states(fixture: &Fixture) -> Vec<(String, FeatureState, Option<FeatureSource>)> {
        let pkg = project(fixture)
            .workspace()
            .unwrap()
            .find_package_by_name("test-package", None)
            .unwrap();
        let mut states: Vec<_> = pkg
            .feature_state()
            .iter()
            .map(|(name, &state)| (name.clone(), state, pkg.feature_source(name)))
            .collect();
        states.sort_by(|a, b| a.0.cmp(&b.0));
        states
    }

    fn enabled_features(fixture: &Fixture) -> Vec<String> {
        let mut features: Vec<String> = project(fixture)
            .user_disabled_features()
            .pkg_root_to_enabled_features()
            .values()
            .flatten()
            .cloned()
            .collect();
        features.sort();
        features
    }

    #[test]
    fn default_features_toggle_and_reset() {
        use FeatureSource::{Default, Implied, User};
        use FeatureState::{Disabled, Enabled};

        let fixture = fixture();
        create_project(
            &fixture,
            &[
                ("default", &["tls-rustls"]),
                ("tls-rustls", &[]),
                ("tls-openssl", &[]),
            ],
        );
        let state = |name: &str, state, source| (name.to_owned(), state, source);
        assert_eq!(
            feature_states(&fixture),
            [
                state("default", Enabled, Some(Default)),
                state("tls-openssl", Disabled, None),
                state("tls-rustls", Enabled, Some(Implied)),
            ]
        );
        fixture.listener.take();

        modify_feature(&fixture, "tls-openssl", FeatureState::Enabled);
        assert_eq!(enabled_features(&fixture), ["tls-openssl"]);
        assert!(disabled_features(&fixture).is_empty());
        assert_eq!(
            feature_states(&fixture)[1],
            state("tls-openssl", Enabled, Some(User))
        );
        assert_eq!(
            fixture.listener.take(),
            [
                Event::ProjectsUpdated(vec!["/src/Cargo.toml".to_owned()]),
                Event::DropPsiCaches,
            ]
        );

        modify_feature(&fixture, "tls-rustls", FeatureState::Disabled);
        assert_eq!(disabled_features(&fixture), ["default", "tls-rustls"]);
        assert_eq!(
            feature_states(&fixture),
            [
                state("default", Disabled, Some(User)),
                state("tls-openssl", Enabled, Some(User)),
                state("tls-rustls", Disabled, Some(User)),
            ]
        );

        // Enabling `default` again brings back `tls-rustls` and drops the overrides
        modify_feature(&fixture, "default", FeatureState::Enabled);
        assert!(disabled_features(&fixture).is_empty());
        assert_eq!(enabled_features(&fixture), ["tls-openssl"]);

        let cargo_project = project(&fixture);
        let pkg = cargo_project
            .workspace()
            .unwrap()
            .find_package_by_name("test-package", None)
            .unwrap();
        fixture.listener.take();
        fixture.service.reset_features(&cargo_project, &[pkg]);
        assert!(project_features_are_default(&fixture));
        assert_eq!(
            fixture.listener.take(),
            [
                Event::ProjectsUpdated(vec!["/src/Cargo.toml".to_owned()]),
                Event::DropPsiCaches,
            ]
        );

        modify_feature(&fixture, "tls-openssl", FeatureState::Enabled);
        modify_feature(&fixture, "default", FeatureState::Disabled);
        fixture.service.reset_features(&project(&fixture), &[]);
        assert!(project_features_are_default(&fixture));
        assert_eq!(
            feature_states(&fixture),
            [
                state("default", Enabled, Some(Default)),
                state("tls-openssl", Disabled, None),
                state("tls-rustls", Enabled, Some(Implied)),
            ]
        );
    }

    fn project_features_are_default(fixture: &Fixture) -> bool {
        project(fixture).user_disabled_features().is_empty()
    }

    #[test]
    fn state_persistence() {
        let original = fixture();
        create_project(&original, &[]);
        let state = original.service.get_state();
        assert_eq!(state.cargo_projects, ["/src/Cargo.toml"]);
        assert_eq!(
            serde_json::to_value(&state).unwrap(),
            serde_json::json!({ "cargoProjects": ["/src/Cargo.toml"] })
        );

        let restored = fixture();
        restored
            .service
            .user_disabled_features_holder()
            .load_state(UserDisabledFeaturesState {
                cargo_projects: vec![CargoProjectFeaturesState {
                    file: "/ws/Cargo.toml".to_owned(),
                    packages: vec![PackageFeaturesState {
                        file: "/ws".to_owned(),
                        features: vec!["foo".to_owned()],
                        enabled_features: vec!["bar".to_owned()],
                    }],
                }],
            });
        restored.service.load_state(CargoProjectsState {
            cargo_projects: vec!["/ws/Cargo.toml".to_owned(), "/other/Cargo.toml".to_owned()],
        });
        let projects = restored.service.refresh_all_projects_sync();
        let manifests: Vec<&str> = projects.iter().map(|it| it.manifest().as_str()).collect();
        assert_eq!(manifests, ["/ws/Cargo.toml", "/other/Cargo.toml"]);
        assert_eq!(
            projects[0]
                .user_disabled_features()
                .pkg_root_to_disabled_features()[&Utf8PathBuf::from("/ws")],
            FxHashSet::from_iter(["foo".to_owned()])
        );
        assert_eq!(
            projects[0]
                .user_disabled_features()
                .pkg_root_to_enabled_features()[&Utf8PathBuf::from("/ws")],
            FxHashSet::from_iter(["bar".to_owned()])
        );
        assert!(projects[1].user_disabled_features().is_empty());

        let empty = fixture();
        empty.service.no_state_loaded();
        assert!(empty.service.initialized());
    }

    #[test]
    fn detach_project() {
        let fixture = fixture();
        create_project(&fixture, &[]);
        fixture.service.detach_cargo_project(&project(&fixture));
        assert!(fixture.service.all_projects().is_empty());
    }

    #[test]
    fn attach_without_toolchain() {
        let fixture = fixture();
        assert!(
            fixture
                .service
                .attach_cargo_project(Utf8Path::new("/ws/Cargo.toml"))
        );
        let projects = fixture.service.refresh_all_projects_sync();
        assert_eq!(projects.len(), 1);
        assert_eq!(projects[0].manifest(), "/ws/Cargo.toml");
        assert_eq!(projects[0].merged_status(), UpdateStatus::NeedsUpdate);
        assert!(
            !fixture
                .service
                .attach_cargo_project(Utf8Path::new("/ws/Cargo.toml"))
        );

        let events = fixture.listener.take();
        assert_eq!(events.first(), Some(&Event::RefreshStarted));
        assert!(events.iter().any(|it| matches!(
            it,
            Event::SyncFinished(SyncResult::Failed { message: Some(_) })
        )));
        assert_eq!(
            events.last(),
            Some(&Event::RefreshFinished(CargoRefreshStatus::Success))
        );
    }

    fn refresh_count(events: &[Event]) -> usize {
        events
            .iter()
            .filter(|it| **it == Event::RefreshStarted)
            .count()
    }

    #[test]
    fn refresh_on_manifest_and_settings_changes() {
        let fixture = fixture();
        fixture.settings.modify(|it| it.auto_update_delay_ms = 0);
        create_project(&fixture, &[]);
        fixture.listener.take();

        fixture
            .vfs
            .write_file(&VfsPath::new_memory("/src/Cargo.toml"), "[package]")
            .unwrap();
        fixture.service.refresh_all_projects_sync();
        assert_eq!(refresh_count(&fixture.listener.take()), 2);

        fixture
            .vfs
            .write_file(&VfsPath::new_memory("/src/lib.rs"), "fn foo() {}")
            .unwrap();
        fixture.settings.modify(|it| it.use_offline = true);
        fixture.service.refresh_all_projects_sync();
        assert_eq!(refresh_count(&fixture.listener.take()), 1);

        fixture
            .settings
            .modify(|it| it.explicit_path_to_stdlib = Some("/stdlib".to_owned()));
        fixture.service.refresh_all_projects_sync();
        assert_eq!(refresh_count(&fixture.listener.take()), 2);

        fixture.settings.modify(|it| it.auto_update_enabled = false);
        fixture
            .vfs
            .write_file(&VfsPath::new_memory("/src/Cargo.toml"), "[workspace]")
            .unwrap();
        fixture.service.refresh_all_projects_sync();
        assert_eq!(refresh_count(&fixture.listener.take()), 1);
    }

    #[test]
    fn manifest_changes_schedule_debounced_refresh() {
        let fixture = fixture();
        fixture.settings.modify(|it| it.auto_update_delay_ms = 100);
        create_project(&fixture, &[]);
        fixture.listener.take();

        for text in ["[dependencies]", "[dependencies]\nfoo = \"1\""] {
            fixture
                .vfs
                .write_file(&VfsPath::new_memory("/src/Cargo.toml"), text)
                .unwrap();
        }
        assert!(fixture.service.is_auto_refresh_pending());
        assert_eq!(refresh_count(&fixture.listener.take()), 0);

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let mut events = Vec::new();
        while refresh_count(&events) == 0 && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(20));
            events.extend(fixture.listener.take());
        }
        assert_eq!(refresh_count(&events), 1);
        assert!(!fixture.service.is_auto_refresh_pending());

        fixture.settings.modify(|it| it.auto_update_enabled = false);
        fixture
            .vfs
            .write_file(&VfsPath::new_memory("/src/Cargo.toml"), "[workspace]")
            .unwrap();
        assert!(!fixture.service.is_auto_refresh_pending());
    }

    #[test]
    fn settings_files() {
        let fixture = fixture();
        create_project(&fixture, &[]);
        let service = CargoSettingsFilesService::new(fixture.vfs.clone());
        let files = service.collect_settings_files(fixture.service.service().as_ref(), false);
        assert_eq!(files.get("/src/Cargo.toml"), Some(&SettingFileType::Config));
        assert_eq!(files.get("/src/Cargo.lock"), Some(&SettingFileType::Config));
        assert_eq!(
            files.get("/src/.cargo/config.toml"),
            Some(&SettingFileType::Config)
        );
        assert!(files.contains_key("/src/build.rs"));
        assert_eq!(
            files.get("/src/tests/it.rs"),
            Some(&SettingFileType::ImplicitTarget)
        );
        assert!(!files.contains_key("/dep/Cargo.toml"));

        fixture.service.remove_all_projects();
        let cached = service.collect_settings_files(fixture.service.service().as_ref(), true);
        assert!(Arc::ptr_eq(&files, &cached));
        assert!(
            service
                .collect_settings_files(fixture.service.service().as_ref(), false)
                .is_empty()
        );
    }
}
