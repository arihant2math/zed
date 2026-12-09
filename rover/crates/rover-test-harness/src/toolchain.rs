//! Ported from intellij-rust: src/test/kotlin/org/rust/cargo/RsWithToolchainTestBase.kt
//! Ported from intellij-rust: src/test/kotlin/org/rust/cargo/RustupTestFixture.kt
//!
//! `RsWithToolchainTestBase`: tests running the real Cargo. Unlike [`RsTestBase`] the project
//! is not in memory but in a temporary directory on disk, and its model comes from
//! `cargo metadata`.

use std::ops::{Deref, DerefMut};

use camino::Utf8PathBuf;
use rover_base::experiments::{Experiments, FeatureOverrideGuard, RsExperiments};
use rover_base::ids::FileId;
use rover_base::vfs::VfsPath;
use rover_cargo::project::settings::{
    RustProjectSettings, RustProjectSettingsService, SettingsRestoreGuard,
};
use rover_cargo::toolchain::RustChannel;
use rover_cargo::toolchain::tools::RustupExt;
use tempfile::TempDir;

use crate::descriptors::ProjectDescriptor;
use crate::file_tree::{FileTree, FileTreeBuilder, TestProject, file_tree};
use crate::fixture::{RsTestBase, TestFixture, check_testmarks};
use crate::stdlib_cache::{TestToolchain, test_toolchain};

/// The configuration of a test running the real Cargo.
#[derive(Debug, Clone)]
pub struct RsWithToolchainTestBase {
    base: RsTestBase,
}

impl RsWithToolchainTestBase {
    /// A test configured like `base`; the project comes from the files the test creates.
    pub fn new(base: RsTestBase) -> RsWithToolchainTestBase {
        RsWithToolchainTestBase {
            base: base.descriptor(ProjectDescriptor::Empty),
        }
    }

    pub fn base(&self) -> &RsTestBase {
        &self.base
    }

    /// Why the test cannot run here: `RustupTestFixture.skipTestReason`, then the
    /// `@MinRustcVersion`/`@MaxRustcVersion` requirements checked against the real toolchain.
    pub fn skip_test_reason(&self) -> Option<String> {
        let Some(toolchain) = test_toolchain() else {
            return Some("No rustup".to_owned());
        };
        if !toolchain.toolchain.is_rustup_available() {
            return Some("No rustup".to_owned());
        }
        if toolchain.stdlib_src.is_none() {
            return Some("No stdlib".to_owned());
        }
        let config = self.base.config();
        if config.min_rustc_version.is_none() && config.max_rustc_version.is_none() {
            return None;
        }
        let name = self.base.name().unwrap_or("<test>");
        let Some(version) = toolchain
            .rustc_info
            .as_ref()
            .and_then(|it| it.version.as_ref())
        else {
            return Some(format!("\"{name}\": failed to query Rust version"));
        };
        let actual = &version.semver;
        if let Some(required) = config.min_rustc_version.as_ref().map(|it| &it.semver)
            && actual < required
        {
            return Some(format!(
                "\"{name}\": At least {required} Rust version required, {actual} found"
            ));
        }
        if let Some(required) = config.max_rustc_version.as_ref().map(|it| &it.semver)
            && actual > required
        {
            return Some(format!(
                "\"{name}\": At most {required} Rust version required, {actual} found"
            ));
        }
        None
    }

    /// `setUp`: an empty project directory with the toolchain of the machine configured.
    #[track_caller]
    pub fn set_up(&self) -> ToolchainFixture {
        let toolchain = test_toolchain().expect("a test with a toolchain is skipped without one");
        let dir = tempfile::Builder::new()
            .prefix("rover-toolchain-test")
            .tempdir()
            .unwrap_or_else(|error| panic!("cannot create a temporary directory: {error}"));
        let root = dir
            .path()
            .canonicalize()
            .ok()
            .and_then(|it| Utf8PathBuf::from_path_buf(it).ok())
            .expect("the temporary directory has a UTF-8 path");
        let project_dir = VfsPath::new_local(&root);
        let fixture = TestFixture::new_in(self.base.clone(), self.base.engine(), project_dir);
        let settings = fixture.db().service::<RustProjectSettingsService>();
        let settings_guard =
            settings.modify_temporary(|it| it.set_toolchain(Some(&*toolchain.toolchain)));
        fixture
            .cargo_projects()
            .set_content_roots(vec![fixture.project_dir().clone()]);
        // Fetching the actual standard library metadata significantly slows down tests.
        let fetch_actual_stdlib =
            Experiments::override_on_thread(RsExperiments::FETCH_ACTUAL_STDLIB_METADATA, false);
        ToolchainFixture {
            fixture,
            toolchain,
            _settings: settings_guard,
            _fetch_actual_stdlib: fetch_actual_stdlib,
            _dir: dir,
        }
    }

    /// Runs `body` like `runTestRunnable`: skipped tests only print the reason, testmarks are
    /// checked around the body.
    #[track_caller]
    pub fn run(&self, body: impl FnOnce(&mut ToolchainFixture)) {
        self.run_with(|it| it, body);
    }

    /// Like [`RsWithToolchainTestBase::run`] with the fixture of a derived test base made by
    /// `set_up` from the toolchain fixture.
    #[track_caller]
    pub fn run_with<T>(
        &self,
        set_up: impl FnOnce(ToolchainFixture) -> T,
        body: impl FnOnce(&mut T),
    ) {
        let name = self.base.name().unwrap_or("<test>");
        if let Some(reason) = self.skip_test_reason() {
            eprintln!("SKIP \"{name}\": {reason}");
            return;
        }
        let mut fixture = set_up(self.set_up());
        check_testmarks(&self.base.config().testmarks, || body(&mut fixture));
    }
}

/// A test project in a temporary directory, with the toolchain of the machine.
pub struct ToolchainFixture {
    fixture: TestFixture,
    toolchain: &'static TestToolchain,
    _settings: SettingsRestoreGuard<RustProjectSettings>,
    _fetch_actual_stdlib: FeatureOverrideGuard,
    _dir: TempDir,
}

impl Deref for ToolchainFixture {
    type Target = TestFixture;

    fn deref(&self) -> &TestFixture {
        &self.fixture
    }
}

impl DerefMut for ToolchainFixture {
    fn deref_mut(&mut self) -> &mut TestFixture {
        &mut self.fixture
    }
}

impl ToolchainFixture {
    pub fn toolchain(&self) -> &'static TestToolchain {
        self.toolchain
    }

    /// `cargoProjectDirectory`.
    pub fn cargo_project_directory(&self) -> &VfsPath {
        self.project_dir()
    }

    /// The project directory as a file, `cargoProjectDirectory.toPsiDirectory(project)`.
    #[track_caller]
    pub fn cargo_project_directory_id(&self) -> FileId {
        self.vfs()
            .find_file(self.project_dir())
            .map(|it| it.file_id())
            .expect("the project directory exists")
    }

    /// `cargoProjectDirectory.findFileByRelativePath(path)`.
    pub fn find_file_by_relative_path(&self, relative: &str) -> Option<FileId> {
        self.vfs()
            .find_file(&self.project_dir().join(relative))
            .map(|it| it.file_id())
    }

    /// The channel of the toolchain, `RunConfigurationTestBase.channel`.
    #[track_caller]
    pub fn channel(&self) -> RustChannel {
        self.toolchain
            .rustc_info
            .as_ref()
            .and_then(|it| it.version.as_ref())
            .map(|it| it.channel)
            .expect("Can't get toolchain channel")
    }

    /// `FileTree.create()`: writes the files to disk and loads the project with Cargo.
    #[track_caller]
    pub fn create(&self, tree: &FileTree) -> TestProject {
        let project = tree.create(self.db(), self.project_dir());
        self.save_all_documents();
        self.refresh_workspace();
        project
    }

    /// `buildProject { ... }`: creates the files of the tree built by `build`.
    #[track_caller]
    pub fn build_project(&self, build: impl FnOnce(&mut FileTreeBuilder)) -> TestProject {
        self.create(&file_tree(build))
    }

    /// `refreshWorkspace`: discovers the Cargo project and runs `cargo metadata`.
    pub fn refresh_workspace(&self) {
        self.cargo_projects().discover_and_refresh_sync();
    }

    /// Writes the unsaved contents of the project files to disk, `saveAllDocuments`, so that
    /// Cargo sees what the editor shows.
    #[track_caller]
    pub fn save_all_documents(&self) {
        let vfs = self.vfs();
        let mut pending = vec![self.cargo_project_directory_id()];
        while let Some(file_id) = pending.pop() {
            if vfs.is_directory(file_id) {
                pending.extend(vfs.children(file_id));
                continue;
            }
            if !vfs.has_overlay(file_id) {
                continue;
            }
            let path = vfs.path(file_id).expect("invariant: a child has a path");
            let text = vfs
                .read_text(file_id)
                .unwrap_or_else(|error| panic!("cannot read {path}: {error}"));
            vfs.write_file(&path, text)
                .unwrap_or_else(|error| panic!("cannot save {path}: {error}"));
        }
    }
}
