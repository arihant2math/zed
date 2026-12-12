//! Ported from intellij-rust: src/test/kotlin/org/rust/cargo/RsWithToolchainTestBase.kt
//! Ported from intellij-rust: src/test/kotlin/org/rust/cargo/RustupTestFixture.kt
//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/annotator/RsWithToolchainAnnotationTestBase.kt
//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/inspections/RsWithToolchainInspectionTestBase.kt
//!
//! `RsWithToolchainTestBase`: tests running the real Cargo. Unlike [`RsTestBase`] the project
//! is not in memory but in a temporary directory on disk, and its model comes from
//! `cargo metadata`.

use std::ops::{Deref, DerefMut};
use std::sync::{Arc, Weak};

use camino::{Utf8Path, Utf8PathBuf};
use rover_base::colors::RsColor;
use rover_base::experiments::{Experiments, FeatureOverrideGuard, RsExperiments};
use rover_base::ids::FileId;
use rover_base::vfs::VfsPath;
use rover_cargo::project::model::{CargoEventListener, CargoProject, CargoProjectsService};
use rover_cargo::project::settings::{
    RustProjectSettings, RustProjectSettingsService, SettingsRestoreGuard,
};
use rover_cargo::project::workspace::{FeatureActivation, PackageOrigin};
use rover_cargo::toolchain::tools::RustupExt;
use rover_cargo::toolchain::{RsToolchainBase, RustChannel};
use rover_db::index::SourceRootKind;
use rover_db::{Change, RoverDb};
use rover_ide::framework::{Annotation, HighlightSeverity};
use rover_ide::typing::paste::Transferable;
use smol_str::SmolStr;
use tempfile::TempDir;

use crate::descriptors::ProjectDescriptor;
use crate::file_tree::{FileTree, FileTreeBuilder, TestProject, file_tree, file_tree_from_text};
use crate::fixture::{RsTestBase, TestFixture, check_testmarks};
use crate::harness::{HighlightFlags, annotation_to_marker};
use crate::hooks::{HighlightRequest, HookError, expect_hook};
use crate::json_runner::{DriverContext, Unsupported};
use crate::kotlin_dsl::file_tree_from_kotlin;
use crate::markers::{
    HighlightCheck, HighlightMarker, STANDARD_HIGHLIGHT_TAGS, extract_carets, parse_highlighting,
};
use crate::stdlib_cache::{TestToolchain, test_toolchain};
use crate::util::trim_indent;

/// The toolchain tests run Cargo with, `RustupTestFixture.toolchain`.
pub fn toolchain() -> Option<Arc<dyn RsToolchainBase>> {
    test_toolchain().map(|it| it.toolchain.clone())
}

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
        let (dir, project_dir) = new_temp_dir();
        let fixture = TestFixture::new_in(
            self.base.clone(),
            self.base.engine(),
            project_dir.clone(),
            false,
        );
        let db = fixture.db().clone();
        let settings = db.service::<RustProjectSettingsService>();
        // The ported tests expect intellij-rust's feature model, where all features are enabled.
        let settings_guard = settings.modify_temporary(|it| {
            it.set_toolchain(Some(&*toolchain.toolchain));
            it.feature_activation = FeatureActivation::All;
        });
        let cargo_projects = fixture.cargo_projects().clone();
        cargo_projects.set_content_roots(vec![project_dir]);
        cargo_projects.subscribe(Arc::new(LibraryRootsUpdater {
            db: Arc::downgrade(&db),
        }));
        // Fetching the actual standard library metadata significantly slows down tests.
        let fetch_actual_stdlib =
            Experiments::override_on_thread(RsExperiments::FETCH_ACTUAL_STDLIB_METADATA, false);
        ToolchainFixture {
            fixture,
            toolchain,
            _settings: settings_guard,
            _fetch_actual_stdlib: fetch_actual_stdlib,
            temp_dirs: vec![dir],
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

/// `RsWithToolchainAnnotationTestBase`: highlighting checks in a project built by Cargo.
#[derive(Debug, Clone)]
pub struct RsWithToolchainAnnotationTestBase {
    base: RsWithToolchainTestBase,
    request: HighlightRequest,
    extra_tags: Vec<SmolStr>,
}

impl RsWithToolchainAnnotationTestBase {
    /// `RsWithToolchainInspectionTestBase(inspectionClass)`.
    pub fn with_inspection(
        base: &RsTestBase,
        inspection: &str,
    ) -> RsWithToolchainAnnotationTestBase {
        RsWithToolchainAnnotationTestBase {
            base: RsWithToolchainTestBase::new(base.clone()),
            request: HighlightRequest {
                inspections: vec![SmolStr::new(inspection)],
                ..HighlightRequest::default()
            },
            extra_tags: Vec::new(),
        }
    }

    /// `RsWithToolchainAnnotatorTestBase(annotatorClass)`.
    pub fn with_annotator(base: &RsTestBase, annotator: &str) -> RsWithToolchainAnnotationTestBase {
        RsWithToolchainAnnotationTestBase {
            base: RsWithToolchainTestBase::new(base.clone()),
            request: HighlightRequest {
                annotators: vec![SmolStr::new(annotator)],
                ..HighlightRequest::default()
            },
            extra_tags: Vec::new(),
        }
    }

    /// `annotationFixture.registerSeverities(RsColor.values().map(RsColor::testSeverity))`.
    pub fn register_color_severities(mut self) -> RsWithToolchainAnnotationTestBase {
        self.extra_tags = RsColor::ALL
            .iter()
            .map(|it| SmolStr::new(it.name()))
            .collect();
        self
    }

    /// `check(checkWarn, checkInfo, checkWeakWarn, ignoreExtraHighlighting) { ... }`: builds
    /// the project and checks the highlighting markup of the file with the caret.
    #[track_caller]
    pub fn check(&self, flags: HighlightFlags, build: impl FnOnce(&mut FileTreeBuilder)) {
        self.check_tree(flags, &file_tree(build));
    }

    /// [`RsWithToolchainAnnotationTestBase::check`] with a built tree.
    #[track_caller]
    pub fn check_tree(&self, flags: HighlightFlags, tree: &FileTree) {
        let mut request = self.request.clone();
        request.batch_mode |= self.base.base().config().batch_mode;
        request.inspections.extend(
            self.base
                .base()
                .config()
                .enabled_inspections
                .iter()
                .cloned(),
        );
        self.base.run(|f| {
            let project = f.create(tree);
            f.check_highlighting_with_tags(
                project.file_with_caret(),
                &request,
                flags,
                &self.extra_tags,
            );
        });
    }
}

/// A test project in a temporary directory, with the toolchain of the machine.
pub struct ToolchainFixture {
    fixture: TestFixture,
    toolchain: &'static TestToolchain,
    _settings: SettingsRestoreGuard<RustProjectSettings>,
    _fetch_actual_stdlib: FeatureOverrideGuard,
    /// The temporary directories, removed after the fixture is disposed.
    temp_dirs: Vec<TempDir>,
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

    pub fn fixture(&self) -> &TestFixture {
        &self.fixture
    }

    pub fn fixture_mut(&mut self) -> &mut TestFixture {
        &mut self.fixture
    }

    /// The Cargo projects of the test, `project.cargoProjects`.
    pub fn cargo_projects(&self) -> &dyn CargoProjectsService {
        &***self.fixture.cargo_projects()
    }

    /// The local path of `relative` in the project directory.
    pub fn local_path(&self, relative: &str) -> Utf8PathBuf {
        local(self.cargo_project_directory()).join(relative)
    }

    /// The root of another temporary directory, `tempDirFixture.getFile(".")`.
    pub fn new_temp_dir(&mut self) -> VfsPath {
        let (temp_dir, path) = new_temp_dir();
        self.temp_dirs.push(temp_dir);
        path
    }

    /// `FileTree.create(project, directory)`: writes the tree without refreshing the Cargo
    /// projects.
    #[track_caller]
    pub fn create_in(&self, tree: &FileTree, directory: &VfsPath) -> TestProject {
        let project = tree.create(self.db(), directory);
        self.fixture.update_macro_expansions();
        project
    }

    /// `FileTree.create()`: writes the files to disk and loads the project with Cargo.
    #[track_caller]
    pub fn create(&self, tree: &FileTree) -> TestProject {
        let project = self.create_in(tree, self.cargo_project_directory());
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
        self.fixture.cargo_projects().discover_and_refresh_sync();
        self.fixture.update_macro_expansions();
    }

    /// `testCargoProjects.refreshAllProjectsSync()`.
    pub fn refresh_all_projects(&self) {
        self.fixture.cargo_projects().refresh_all_projects_sync();
        self.fixture.update_macro_expansions();
    }

    /// `testCargoProjects.attachCargoProject(manifest)` for a manifest relative to the project
    /// directory.
    pub fn attach_cargo_project(&self, manifest: &str) -> bool {
        let attached = self
            .cargo_projects()
            .attach_cargo_project(&self.local_path(manifest));
        self.fixture.update_macro_expansions();
        attached
    }

    /// `testCargoProjects.attachCargoProjects(manifests)` for manifests relative to the project
    /// directory.
    pub fn attach_cargo_projects(&self, manifests: &[&str]) {
        let manifests: Vec<Utf8PathBuf> = manifests.iter().map(|it| self.local_path(it)).collect();
        self.cargo_projects().attach_cargo_projects(&manifests);
        self.fixture.update_macro_expansions();
    }

    /// Excludes a directory of the project from the indices, `excludeDirectoryFromIndex`.
    #[track_caller]
    pub fn exclude_directory_from_index(&self, relative: &str) {
        let path = self.cargo_project_directory().join(relative);
        expect_hook(self.fixture.hooks().exclude_from_index(self.db(), &path));
        self.fixture.update_macro_expansions();
    }

    /// `myFixture.openFileInEditor(file)`: opens a project file, moving its caret markers into
    /// the editor.
    #[track_caller]
    pub fn open_file_in_editor(&mut self, relative: &str) {
        self.fixture.configure_from_temp_project_file(relative);
    }

    /// `myFixture.openFileInEditor(file)` for a file anywhere, e.g. in a dependency.
    #[track_caller]
    pub fn open_path_in_editor(&mut self, path: &VfsPath) {
        let file_id = self
            .db()
            .vfs()
            .find_file(path)
            .unwrap_or_else(|| panic!("Can't find `{path}`"))
            .file_id();
        self.fixture.open_file_id_in_editor(file_id);
    }

    /// `myFixture.doHighlighting(minimalSeverity)`: the highlights of the file in the editor at
    /// least as severe as `minimal_severity`.
    #[track_caller]
    pub fn do_highlighting(
        &self,
        request: &HighlightRequest,
        minimal_severity: HighlightSeverity,
    ) -> Vec<Annotation> {
        let mut annotations = expect_hook(self.fixture.hooks().highlight(
            self.db(),
            self.fixture.file_id(),
            request,
        ));
        annotations.retain(|it| it.severity >= minimal_severity);
        annotations
    }

    /// `configureFromExistingVirtualFile(file)` followed by `checkHighlighting(checkWarn,
    /// checkInfo, checkWeakWarn, ignoreExtraHighlighting)`: the highlighting markup of the file
    /// is the expectation; the file is saved without it before highlighting.
    #[track_caller]
    pub fn check_highlighting(
        &mut self,
        relative: &str,
        request: &HighlightRequest,
        flags: HighlightFlags,
    ) {
        self.check_highlighting_with_tags(relative, request, flags, &[]);
    }

    /// [`ToolchainFixture::check_highlighting`] also recognizing the markup `extra_tags` of
    /// registered severities.
    #[track_caller]
    pub fn check_highlighting_with_tags(
        &mut self,
        relative: &str,
        request: &HighlightRequest,
        flags: HighlightFlags,
        extra_tags: &[SmolStr],
    ) {
        let tags: Vec<&str> = STANDARD_HIGHLIGHT_TAGS
            .iter()
            .copied()
            .chain(extra_tags.iter().map(SmolStr::as_str))
            .collect();
        let tags = tags.as_slice();
        let text = self.load_text(relative);
        let expected = parse_highlighting(&extract_carets(&text).text, tags);
        let without_markup = parse_highlighting(&text, tags).text;
        if without_markup != text {
            self.save_text(relative, &without_markup);
        }
        self.open_file_in_editor(relative);
        let actual: Vec<HighlightMarker> = self
            .do_highlighting(request, HighlightSeverity::Information)
            .iter()
            .map(annotation_to_marker)
            .collect();
        let check = HighlightCheck {
            check_warnings: flags.check_warn,
            check_infos: flags.check_info,
            check_weak_warnings: flags.check_weak_warn,
            ignore_extra_highlighting: flags.ignore_extra_highlighting,
            extra_tags: extra_tags.to_vec(),
        };
        check.assert_matches(&expected, &actual);
    }

    /// Replaces the text of a project file on disk, `VfsUtil.saveText`.
    #[track_caller]
    pub fn save_text(&self, relative: &str, text: &str) {
        let path = self.cargo_project_directory().join(relative);
        self.db()
            .vfs()
            .write_file(&path, text)
            .unwrap_or_else(|error| panic!("cannot write {path}: {error}"));
        let mut change = Change::new();
        change.reload_file(path);
        self.db()
            .apply_change(change)
            .unwrap_or_else(|error| panic!("cannot reload {relative}: {error}"));
    }

    /// The text of a project file, `VfsUtil.loadText`.
    #[track_caller]
    pub fn load_text(&self, relative: &str) -> String {
        let file_id = self
            .fixture
            .find_file_in_temp_dir(relative)
            .unwrap_or_else(|| panic!("Can't find `{relative}`"));
        self.db()
            .file_text(file_id)
            .unwrap_or_else(|| panic!("`{relative}` is not a file"))
            .to_string()
    }

    /// Writes the unsaved contents of the project files to disk, `saveAllDocuments`, so that
    /// Cargo sees what the editor shows. The save listeners of the engine run before each file
    /// is written and may change its text.
    #[track_caller]
    pub fn save_all_documents(&self) {
        let vfs = self.vfs();
        let mut unsaved = Vec::new();
        let mut pending = vec![self.cargo_project_directory_id()];
        while let Some(file_id) = pending.pop() {
            if vfs.is_directory(file_id) {
                pending.extend(vfs.children(file_id));
            } else if vfs.has_overlay(file_id) {
                unsaved.push(file_id);
            }
        }
        for file_id in unsaved {
            match self.hooks().before_document_saving(self.db(), file_id) {
                Ok(()) | Err(HookError::Unwired(_)) => {}
                Err(error) => expect_hook(Err(error)),
            }
            let path = vfs.path(file_id).expect("invariant: a child has a path");
            let text = vfs
                .read_text(file_id)
                .unwrap_or_else(|error| panic!("cannot read {path}: {error}"));
            vfs.write_file(&path, text)
                .unwrap_or_else(|error| panic!("cannot save {path}: {error}"));
        }
    }

    /// [`ToolchainFixture::save_all_documents`] including the modifications of the editor,
    /// which shows the text the save listeners left afterwards.
    #[track_caller]
    pub fn save_all_documents_with_editor(&mut self) {
        self.fixture.commit_editor();
        self.save_all_documents();
        if self.fixture.has_editor() {
            self.fixture
                .with_editor(|db, editor| editor.sync_with_db(db));
        }
    }
}

#[track_caller]
fn local(path: &VfsPath) -> &Utf8Path {
    path.as_local()
        .unwrap_or_else(|| panic!("`{path}` is not a local path"))
}

/// A fresh temporary directory with its canonical path, so that paths reported by Cargo match
/// the paths of the test; `TempDirTestFixtureImpl` for directories outliving a fixture.
#[track_caller]
pub fn new_temp_dir() -> (TempDir, VfsPath) {
    let temp_dir = tempfile::Builder::new()
        .prefix("rover-toolchain-test")
        .tempdir()
        .unwrap_or_else(|error| panic!("cannot create a temporary directory: {error}"));
    let path = temp_dir
        .path()
        .canonicalize()
        .ok()
        .and_then(|it| Utf8PathBuf::from_path_buf(it).ok())
        .unwrap_or_else(|| panic!("bad temporary directory {}", temp_dir.path().display()));
    (temp_dir, VfsPath::new_local(path))
}

/// Keeps the library roots of the database in sync with the Cargo projects: the files of
/// dependencies and of the standard library are library files, the project model roots of
/// IntelliJ.
struct LibraryRootsUpdater {
    db: Weak<RoverDb>,
}

impl CargoEventListener for LibraryRootsUpdater {
    fn cargo_projects_updated(
        &self,
        _service: &dyn CargoProjectsService,
        projects: &[Arc<CargoProject>],
    ) {
        let Some(db) = self.db.upgrade() else {
            return;
        };
        let library_roots: Vec<VfsPath> = projects
            .iter()
            .filter_map(|it| it.workspace())
            .flat_map(|ws| ws.packages())
            .filter(|pkg| pkg.origin() != PackageOrigin::Workspace)
            .map(|pkg| pkg.content_root_url().to_owned())
            .filter(|url| !url.is_empty())
            .map(|url| VfsPath::parse(&url))
            .collect();
        db.set_source_root_classifier(move |_, path| {
            if library_roots.iter().any(|root| path.starts_with(root)) {
                SourceRootKind::Library
            } else {
                SourceRootKind::Workspace
            }
        });
    }
}

/// `check(checkWarn, checkInfo, checkWeakWarn, ignoreExtraHighlighting) { ... }` of
/// `RsWithToolchainAnnotatorTestBase(annotatorClass)` and
/// `RsWithToolchainInspectionTestBase(inspectionClass)` tests, the tree given as a lambda.
pub fn toolchain_annotation_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let [symbol] = ctx.file.base_class_symbols()[..] else {
        return Err(Unsupported::new(
            "expected a single annotator or inspection class",
        ));
    };
    let class = symbol.trim_end_matches("::class");
    let base = ctx.base();
    let mut test_base = if ctx
        .file
        .class_chain()
        .any(|it| it == "RsWithToolchainInspectionTestBase")
    {
        RsWithToolchainAnnotationTestBase::with_inspection(&base, class)
    } else {
        RsWithToolchainAnnotationTestBase::with_annotator(&base, class)
    };
    if ctx
        .file
        .helpers
        .iter()
        .any(|it| it.contains("registerSeverities"))
    {
        test_base = test_base.register_color_severities();
    }
    if call.named("context").is_some() {
        return Err(Unsupported::new("`check` with a context needs a hand port"));
    }
    let lambda = call
        .positional()
        .last()
        .and_then(|it| it.as_code())
        .ok_or_else(|| Unsupported::new("`check` needs a tree builder lambda"))?;
    let tree = file_tree_from_kotlin(lambda)?;
    let defaults = HighlightFlags::default();
    let flags = HighlightFlags {
        check_warn: call.named_bool("checkWarn").unwrap_or(defaults.check_warn),
        check_info: call.named_bool("checkInfo").unwrap_or(defaults.check_info),
        check_weak_warn: call
            .named_bool("checkWeakWarn")
            .unwrap_or(defaults.check_weak_warn),
        ignore_extra_highlighting: call
            .named_bool("ignoreExtraHighlighting")
            .unwrap_or(defaults.ignore_extra_highlighting),
    };
    test_base.check_tree(flags, &tree);
    Ok(())
}

/// `RsConvertJsonToStructCopyPasteToolchainTest.doCopyPasteTest(before, after, toPaste)`: pastes
/// JSON at the caret of a project loaded by Cargo, so whether `serde` is a dependency comes from
/// the real manifest.
pub fn convert_json_to_struct_copy_paste_driver(
    ctx: &DriverContext<'_>,
) -> Result<(), Unsupported> {
    let call = ctx.call;
    let (before, after, to_paste) = (call.string(0)?, call.string(1)?, call.string(2)?);
    let tree = file_tree_from_text(before);
    RsWithToolchainTestBase::new(ctx.base()).run(|f| {
        let project = f.create(&tree);
        let contents = Transferable::new(Some(to_paste.to_owned()));
        f.configure_from_temp_project_file(project.file_with_caret());
        let hooks = f.hooks().clone();
        f.with_editor(|db, editor| expect_hook(hooks.paste(db, editor, &contents)));
        assert_eq!(trim_indent(after), f.file_text());
    });
    Ok(())
}
