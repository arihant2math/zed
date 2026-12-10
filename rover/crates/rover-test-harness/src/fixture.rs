//! Ported from intellij-rust: src/test/kotlin/org/rust/RsTestBase.kt
//! Ported from intellij-rust: src/test/kotlin/org/rust/InlineFile.kt
//! Ported from intellij-rust: src/test/kotlin/org/rust/CheckTestmarkHit.kt
//! Ported from intellij-rust: src/test/kotlin/org/rust/MockEdition.kt
//! Ported from intellij-rust: src/test/kotlin/org/rust/MockAdditionalCfgOptions.kt
//! Ported from intellij-rust: src/test/kotlin/org/rust/MockCargoFeatures.kt
//! Ported from intellij-rust: src/test/kotlin/org/rust/RustcVersion.kt
//! Ported from intellij-rust: src/test/kotlin/org/rust/WithDumbMode.kt
//! Ported from intellij-rust: src/test/kotlin/org/rust/WithExcludedPaths.kt
//! Ported from intellij-rust: src/test/kotlin/org/rust/WithExperimentalFeatures.kt
//! Ported from intellij-rust: src/test/kotlin/org/rust/WithoutExperimentalFeatures.kt
//! Ported from intellij-rust: src/test/kotlin/org/rust/WithDisabledMacroExpansion.kt
//! Ported from intellij-rust: src/test/kotlin/org/rust/ExpandMacros.kt
//! Ported from intellij-rust: src/test/kotlin/org/rust/WithEnabledInspections.kt
//!
//! `RsTestBase` as a builder of test configurations (the JUnit annotations become builder
//! calls) and [`TestFixture`], the per-test project: a database with an in-memory VFS, a test
//! Cargo project from a [`ProjectDescriptor`], and an editor on the file under test.

use std::fmt;
use std::sync::{Arc, LazyLock};

use parking_lot::RwLock;
use regex::Regex;
use rover_base::experiments::{Experiments, FeatureOverrideGuard, RsExperiments};
use rover_base::ids::FileId;
use rover_base::notifications::RecordingNotificationSink;
use rover_base::openapiext::{Testmark, TestmarkPred};
use rover_base::settings::{ExcludedPath, ExclusionType, RsCodeInsightSettings};
use rover_base::task_queue::RsProjectTaskQueueService;
use rover_base::text::{TextRange, TextSize};
use rover_base::vfs::{Vfs, VfsPath};
use rover_cargo::cargo::CfgOptions;
use rover_cargo::project::model::CargoProjectsService;
use rover_cargo::project::model::impl_::{
    RestoreOnDrop, TestCargoProjectsServiceImpl, default_edition_for_tests,
};
use rover_cargo::project::settings::RustProjectSettingsService;
use rover_cargo::project::workspace::{CargoWorkspace, Edition, PackageFeature, PackageOrigin};
use rover_cargo::toolchain::RustChannel;
use rover_cargo::toolchain::impl_::RustcVersion;
use rover_cargo::util::ToolchainUtilStrExt;
use rover_core::psi::rs_psi_manager::RsPsiManager;
use rover_core::stubs::stub_indexing::register_stub_indexing;
use rover_db::edit::text_diff;
use rover_db::index::SourceRootKind;
use rover_db::{Change, RoverDb};
use rover_ide::framework::{Editor, RangeMarkerId};
use rustc_hash::FxHashMap;
use smol_str::SmolStr;

use crate::descriptors::ProjectDescriptor;
use crate::file_tree::{Entry, FileTree, TestProject, file_tree_from_text};
use crate::hooks::{
    HighlightRequest, MacroExpansionScope, TestEngineHooks, engine_hooks, expect_hook,
};
use crate::markers::{
    CaretState, LineMarker, extract_carets, find_line_markers, find_single_line_marker,
    has_caret_marker, render_carets, replace_caret_marker,
};
use crate::test_wrapping::{TestUnwrapper, TestWrapping};
use crate::undo::{CommandGroupId, EditorState, UndoManager};
use crate::util::{convert_line_separators, trim_indent};

/// Decides by path which files a test may load the syntax tree of.
pub type PathFilter = Arc<dyn Fn(&VfsPath) -> bool + Send + Sync>;

/// A step of a test's `setUp` beyond its annotations, e.g. a service a `with...` helper of
/// the Kotlin test installs around the test body.
pub type SetUp = Arc<dyn Fn(&mut TestFixture) + Send + Sync>;

/// The root of every test project, IntelliJ's light temp directory.
pub const PROJECT_DIR: &str = "/src";

/// Everything the JUnit annotations of a test configure.
#[derive(Clone, Default)]
pub struct TestConfig {
    /// `@ProjectDescriptor`.
    pub descriptor: ProjectDescriptor,
    /// `@MockEdition`.
    pub edition: Option<Edition>,
    /// `@BothEditions`.
    pub both_editions: bool,
    /// `@MockAdditionalCfgOptions`.
    pub cfg_options: Vec<String>,
    /// `@MockCargoFeatures`.
    pub cargo_features: Vec<String>,
    /// `@WithExperimentalFeatures` and `@WithoutExperimentalFeatures`.
    pub experimental_features: Vec<(SmolStr, bool)>,
    /// `@MockRustcVersion`.
    pub mock_rustc_version: Option<String>,
    /// `@MinRustcVersion`, the version in [`RustcVersion::semver`].
    pub min_rustc_version: Option<RustcVersion>,
    /// `@MaxRustcVersion`, the version in [`RustcVersion::semver`].
    pub max_rustc_version: Option<RustcVersion>,
    /// `@SkipTestWrapping`: `Some(empty)` skips all wrappings.
    pub skip_test_wrapping: Option<Vec<TestWrapping>>,
    /// The wrapping of the test class, `testWrapping`.
    pub test_wrapping: TestWrapping,
    /// `@WithDumbMode`: `Some(true)` for dumb, `Some(false)` for smart, `None` for the
    /// default of the test base (`runInMode`).
    pub dumb_mode: Option<bool>,
    /// `@WithExcludedPath`.
    pub excluded_paths: Vec<ExcludedPath>,
    /// `@ExpandMacros`.
    pub expand_macros: Option<(MacroExpansionScope, String)>,
    /// `@WithDisabledMacroExpansion`.
    pub disabled_macro_expansion: bool,
    /// Files whose syntax tree must not be loaded, `checkAstNotLoaded`.
    pub ast_not_loaded: Option<PathFilter>,
    /// `@CheckTestmarkHit` (`true`) and `@CheckTestmarkNotHit` (`false`).
    pub testmarks: Vec<(&'static Testmark, bool)>,
    /// `@WithEnabledInspections`.
    pub enabled_inspections: Vec<SmolStr>,
    /// `@BatchMode`.
    pub batch_mode: bool,
    /// `followMacroExpansions`: the element at a marker inside a macro call is the element its
    /// token expands to.
    pub follow_macro_expansions: bool,
    /// The engine the test runs against; [`engine_hooks`] when `None`.
    pub hooks: Option<Arc<dyn TestEngineHooks>>,
    /// Runs last when the fixture is set up.
    pub set_up: Vec<SetUp>,
}

impl fmt::Debug for TestConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TestConfig")
            .field("descriptor", &self.descriptor)
            .field("edition", &self.edition)
            .field("both_editions", &self.both_editions)
            .field("cfg_options", &self.cfg_options)
            .field("cargo_features", &self.cargo_features)
            .field("experimental_features", &self.experimental_features)
            .field("mock_rustc_version", &self.mock_rustc_version)
            .field("test_wrapping", &self.test_wrapping)
            .field("dumb_mode", &self.dumb_mode)
            .field("testmarks", &self.testmarks.len())
            .field("follow_macro_expansions", &self.follow_macro_expansions)
            .finish_non_exhaustive()
    }
}

/// `RsTestBase`: the configuration of a test, built from the equivalents of its annotations.
#[derive(Debug, Clone, Default)]
pub struct RsTestBase {
    name: Option<String>,
    config: TestConfig,
}

impl RsTestBase {
    pub fn new() -> RsTestBase {
        RsTestBase::default()
    }

    /// Names the test in skip messages and golden file lookups.
    pub fn named(mut self, name: &str) -> RsTestBase {
        self.name = Some(name.to_owned());
        self
    }

    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    pub fn config(&self) -> &TestConfig {
        &self.config
    }

    pub fn config_mut(&mut self) -> &mut TestConfig {
        &mut self.config
    }

    pub fn with_config(mut self, config: TestConfig) -> RsTestBase {
        self.config = config;
        self
    }

    pub fn descriptor(mut self, descriptor: ProjectDescriptor) -> RsTestBase {
        self.config.descriptor = descriptor;
        self
    }

    pub fn edition(mut self, edition: Edition) -> RsTestBase {
        self.config.edition = Some(edition);
        self
    }

    pub fn both_editions(mut self) -> RsTestBase {
        self.config.both_editions = true;
        self
    }

    pub fn cfg_options(mut self, options: &[&str]) -> RsTestBase {
        self.config
            .cfg_options
            .extend(options.iter().map(|it| (*it).to_owned()));
        self
    }

    pub fn cargo_features(mut self, features: &[&str]) -> RsTestBase {
        self.config
            .cargo_features
            .extend(features.iter().map(|it| (*it).to_owned()));
        self
    }

    pub fn experimental_feature(mut self, feature: &str, enabled: bool) -> RsTestBase {
        self.config
            .experimental_features
            .push((SmolStr::new(feature), enabled));
        self
    }

    pub fn without_experimental_feature(self, feature: &str) -> RsTestBase {
        self.experimental_feature(feature, false)
    }

    pub fn mock_rustc_version(mut self, version: &str) -> RsTestBase {
        self.config.mock_rustc_version = Some(version.to_owned());
        self
    }

    #[track_caller]
    pub fn min_rustc_version(mut self, version: &str) -> RsTestBase {
        self.config.min_rustc_version = Some(parse_sem_ver(version));
        self
    }

    #[track_caller]
    pub fn max_rustc_version(mut self, version: &str) -> RsTestBase {
        self.config.max_rustc_version = Some(parse_sem_ver(version));
        self
    }

    /// `@SkipTestWrapping` without arguments: skips every wrapping.
    pub fn skip_test_wrapping(mut self) -> RsTestBase {
        self.config.skip_test_wrapping = Some(Vec::new());
        self
    }

    /// `@SkipTestWrapping(...)` with the given wrappings.
    pub fn skip_test_wrappings(mut self, wrappings: &[TestWrapping]) -> RsTestBase {
        self.config
            .skip_test_wrapping
            .get_or_insert_with(Vec::new)
            .extend_from_slice(wrappings);
        self
    }

    pub fn test_wrapping(mut self, wrapping: TestWrapping) -> RsTestBase {
        self.config.test_wrapping = wrapping;
        self
    }

    pub fn with_dumb_mode(self) -> RsTestBase {
        self.dumb_mode(true)
    }

    pub fn dumb_mode(mut self, dumb: bool) -> RsTestBase {
        self.config.dumb_mode = Some(dumb);
        self
    }

    /// `@WithExcludedPath(path)`.
    pub fn with_excluded_path(self, path: &str) -> RsTestBase {
        self.with_excluded_path_only_methods(path, false)
    }

    /// `@WithExcludedPath(path, onlyMethods)`.
    pub fn with_excluded_path_only_methods(mut self, path: &str, only_methods: bool) -> RsTestBase {
        let type_ = if only_methods {
            ExclusionType::Methods
        } else {
            ExclusionType::ItemsAndMethods
        };
        self.config
            .excluded_paths
            .push(ExcludedPath::new(path, type_));
        self
    }

    pub fn expand_macros(mut self, scope: MacroExpansionScope, cache: &str) -> RsTestBase {
        self.config.expand_macros = Some((scope, cache.to_owned()));
        self
    }

    pub fn disabled_macro_expansion(mut self) -> RsTestBase {
        self.config.disabled_macro_expansion = true;
        self
    }

    /// Fails the test when the syntax tree of a file accepted by `forbidden` is loaded.
    pub fn check_ast_not_loaded(
        mut self,
        forbidden: impl Fn(&VfsPath) -> bool + Send + Sync + 'static,
    ) -> RsTestBase {
        self.config.ast_not_loaded = Some(Arc::new(forbidden));
        self
    }

    pub fn check_testmark_hit(mut self, testmark: &'static Testmark) -> RsTestBase {
        self.config.testmarks.push((testmark, true));
        self
    }

    pub fn check_testmark_not_hit(mut self, testmark: &'static Testmark) -> RsTestBase {
        self.config.testmarks.push((testmark, false));
        self
    }

    pub fn enabled_inspections(mut self, inspections: &[&str]) -> RsTestBase {
        self.config
            .enabled_inspections
            .extend(inspections.iter().map(SmolStr::new));
        self
    }

    pub fn batch_mode(mut self) -> RsTestBase {
        self.config.batch_mode = true;
        self
    }

    /// `override val followMacroExpansions = true`.
    pub fn follow_macro_expansions(mut self) -> RsTestBase {
        self.config.follow_macro_expansions = true;
        self
    }

    /// Runs the test against `hooks` instead of the installed engine.
    pub fn hooks(mut self, hooks: Arc<dyn TestEngineHooks>) -> RsTestBase {
        self.config.hooks = Some(hooks);
        self
    }

    pub(crate) fn engine(&self) -> Arc<dyn TestEngineHooks> {
        self.config.hooks.clone().unwrap_or_else(engine_hooks)
    }

    fn should_skip_test_wrapping(&self) -> bool {
        let wrapping = self.config.test_wrapping;
        if wrapping == TestWrapping::None {
            return false;
        }
        self.config
            .skip_test_wrapping
            .as_ref()
            .is_some_and(|it| it.is_empty() || it.contains(&wrapping))
    }

    /// The descriptor the test runs with and whether the current wrapping is skipped,
    /// `rustProjectDescriptor`.
    pub fn effective_descriptor(&self) -> (ProjectDescriptor, bool) {
        let base = self.config.descriptor.clone();
        if self.should_skip_test_wrapping() {
            return (base, true);
        }
        match self.config.test_wrapping.wrap_project_descriptor(&base) {
            Some(wrapped) => (wrapped, false),
            None => (base, true),
        }
    }

    /// Why the test cannot run, `skipTestReason`.
    pub fn skip_test_reason(&self) -> Option<String> {
        let (descriptor, skip_wrapping) = self.effective_descriptor();
        if let Some(reason) = descriptor.skip_test_reason() {
            return Some(reason);
        }
        if skip_wrapping {
            return Some(format!(
                "this test is marked to skip the wrapping `{}`",
                self.config.test_wrapping.name()
            ));
        }
        check_rustc_version_requirements(&self.config, || descriptor.rustc_info()?.version.map(Ok))
    }

    /// Sets up a fixture without running anything.
    #[track_caller]
    pub fn set_up(&self) -> TestFixture {
        TestFixture::new(self.clone(), self.engine())
    }

    /// Sets up a fixture with explicit hooks.
    #[track_caller]
    pub fn set_up_with_hooks(&self, hooks: Arc<dyn TestEngineHooks>) -> TestFixture {
        TestFixture::new(self.clone(), hooks)
    }

    /// Runs `body` like `runTestRunnable`: skipped tests only print the reason; testmarks are
    /// checked around the body; `@BothEditions` runs it with editions 2015 and 2018.
    #[track_caller]
    pub fn run(&self, body: impl Fn(&mut TestFixture)) {
        self.run_with_hooks(self.engine(), body);
    }

    #[track_caller]
    pub fn run_with_hooks(&self, hooks: Arc<dyn TestEngineHooks>, body: impl Fn(&mut TestFixture)) {
        let name = self.name.as_deref().unwrap_or("<test>");
        if let Some(reason) = self.skip_test_reason() {
            eprintln!("SKIP \"{name}\": {reason}");
            return;
        }
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            if self.config.both_editions {
                assert!(
                    self.config.edition.is_none(),
                    "Can't mix `BothEditions` and `MockEdition` annotations"
                );
                for edition in [Edition::Edition2015, Edition::Edition2018] {
                    let mut fixture = TestFixture::new(self.clone(), hooks.clone());
                    let cargo_projects = fixture.cargo_projects.clone();
                    check_testmarks(&self.config.testmarks, || {
                        cargo_projects.with_edition(edition, || body(&mut fixture))
                    });
                }
            } else {
                let mut fixture = TestFixture::new(self.clone(), hooks.clone());
                check_testmarks(&self.config.testmarks, || body(&mut fixture));
            }
        }));
        if let Err(payload) = result {
            let wrapping = self.config.test_wrapping;
            if wrapping != TestWrapping::None {
                eprintln!(
                    "Note: this test was run using `TestWrapping.{}`.",
                    wrapping.name()
                );
                eprintln!("      This means that the test content was {wrapping}.");
                eprintln!(
                    "      If the test is not supposed to work with wrapping, use `.skip_test_wrapping()`"
                );
            }
            std::panic::resume_unwind(payload);
        }
    }
}

/// `RsTestBase.getResourceAsString`: the text of the plugin resource at `path`, relative to the
/// resource root of the engine, or `None` if there is no such resource.
pub fn resource_as_string(path: &str) -> Option<String> {
    std::fs::read_to_string(
        crate::util::rover_root()
            .join("crates/rover-base/resources")
            .join(path),
    )
    .ok()
}

/// `RsTestBase.checkHtmlStyle`: the body of a description page starts with a capital letter and
/// ends with a period.
#[track_caller]
pub fn check_html_style(html: &str) {
    if let Err(message) = html_style(html) {
        panic!("{message}");
    }
}

/// What [`check_html_style`] fails with.
pub fn html_style(html: &str) -> Result<(), &'static str> {
    static BODY: LazyLock<Regex> =
        LazyLock::new(|| Regex::new("(?s)<body>(.*)</body>").expect("invariant: a valid regex"));
    let body = BODY
        .captures(html)
        .map_or(html, |it| it.get(1).map_or("", |it| it.as_str()))
        .trim();
    if !body.chars().next().is_some_and(char::is_uppercase) {
        return Err("Please start description with the capital latter");
    }
    if !body.ends_with('.') {
        return Err("Please end description with a period");
    }
    Ok(())
}

/// `checkRustcVersionRequirements`: why the rustc version from `rustc_version` does not
/// satisfy `@MinRustcVersion` and `@MaxRustcVersion`. The supplier is only called when the test
/// has a requirement; `None` skips the check, an error is the skip reason itself.
pub fn check_rustc_version_requirements(
    config: &TestConfig,
    rustc_version: impl FnOnce() -> Option<Result<RustcVersion, String>>,
) -> Option<String> {
    if config.min_rustc_version.is_none() && config.max_rustc_version.is_none() {
        return None;
    }
    let rustc_version = match rustc_version()? {
        Ok(version) => version.semver,
        Err(reason) => return Some(reason),
    };
    if let Some(required) = config.min_rustc_version.as_ref().map(|it| &it.semver)
        && rustc_version < *required
    {
        return Some(format!(
            "At least {required} Rust version required, {rustc_version} found"
        ));
    }
    if let Some(required) = config.max_rustc_version.as_ref().map(|it| &it.semver)
        && rustc_version > *required
    {
        return Some(format!(
            "At most {required} Rust version required, {rustc_version} found"
        ));
    }
    None
}

/// Checks all testmarks around `f`, `collectTestmarksFromAnnotations().checkHit(f)`.
pub fn check_testmarks<R>(testmarks: &[(&'static Testmark, bool)], f: impl FnOnce() -> R) -> R {
    match testmarks.split_first() {
        None => f(),
        Some((&(testmark, true), rest)) => testmark.check_hit(|| check_testmarks(rest, f)),
        Some((&(testmark, false), rest)) => testmark.check_not_hit(|| check_testmarks(rest, f)),
    }
}

/// Parses a `MockRustcVersion` like `1.48.0-nightly`, `RsTestBase.parse`.
#[track_caller]
pub fn parse_mock_rustc_version(version: &str) -> RustcVersion {
    let re = Regex::new(r"^(\d+\.\d+\.\d+)(.*)$").expect("invariant: a valid regex");
    let Some(captures) = re.captures(version) else {
        panic!("{version} should match `(\\d+\\.\\d+\\.\\d+)(.*)` pattern");
    };
    let semver = parse_sem_ver(&captures[1]).semver;
    let suffix = &captures[2];
    let channel = if suffix.is_empty() {
        RustChannel::Stable
    } else if suffix.starts_with("-beta") {
        RustChannel::Beta
    } else if suffix.starts_with("-nightly") {
        RustChannel::Nightly
    } else {
        RustChannel::Default
    };
    RustcVersion::new(semver, "", channel)
}

/// `String.parseSemVer()`, as the version of a [`RustcVersion`] of the default channel.
#[track_caller]
pub fn parse_sem_ver(version: &str) -> RustcVersion {
    RustcVersion::new(version.parse_semver(), "", RustChannel::Default)
}

/// Parses `MockCargoFeatures` entries like `foo`, `pkg/foo` or `foo = [bar, baz]`.
pub fn parse_mock_cargo_features(
    features: &[String],
    workspaces: &[CargoWorkspace],
) -> FxHashMap<PackageFeature, Vec<String>> {
    let mut packages = FxHashMap::default();
    for workspace in workspaces {
        for pkg in workspace.packages() {
            packages.insert(pkg.name().to_owned(), pkg);
        }
    }
    let mut result = FxHashMap::default();
    for feature_with_deps in features {
        let (feature, deps) = match feature_with_deps.find('=') {
            None => (feature_with_deps.as_str(), Vec::new()),
            Some(index) => {
                let deps = feature_with_deps[index + 1..]
                    .trim()
                    .trim_start_matches('[')
                    .trim_end_matches(']')
                    .trim()
                    .split(',')
                    .map(|it| it.trim().to_owned())
                    .collect();
                (feature_with_deps[..index].trim(), deps)
            }
        };
        let (pkg_name, feature_name) = feature.split_once('/').unwrap_or(("test-package", feature));
        let Some(pkg) = packages.get(pkg_name) else {
            continue;
        };
        result.insert(PackageFeature::new(pkg.clone(), feature_name), deps);
    }
    result
}

/// A test project: the database, the Cargo project and the editor of the file under test.
pub struct TestFixture {
    base: RsTestBase,
    descriptor: ProjectDescriptor,
    hooks: Arc<dyn TestEngineHooks>,
    db: Arc<RoverDb>,
    cargo_projects: Arc<TestCargoProjectsServiceImpl>,
    code_insight_settings: Arc<RwLock<RsCodeInsightSettings>>,
    project_dir: VfsPath,
    editor: Option<Editor>,
    /// The carets of the editor but the primary one, as range markers of the editor.
    secondary_carets: Vec<RangeMarkerId>,
    /// The selections of the secondary carets, as range markers of the editor.
    secondary_selections: Vec<RangeMarkerId>,
    undo_manager: UndoManager,
    unwrapper: Option<TestUnwrapper>,
    _restore: Vec<RestoreOnDrop>,
    _features: Vec<FeatureOverrideGuard>,
}

impl TestFixture {
    /// `setUp`.
    #[track_caller]
    fn new(base: RsTestBase, hooks: Arc<dyn TestEngineHooks>) -> TestFixture {
        TestFixture::new_in(base, hooks, VfsPath::new_memory(PROJECT_DIR), true)
    }

    /// `setUp` of a fixture whose project lives in `project_dir`. Unless the test configures
    /// macro expansion, `default_macro_expansion` sets the expansion scope of light tests up.
    #[track_caller]
    pub(crate) fn new_in(
        base: RsTestBase,
        hooks: Arc<dyn TestEngineHooks>,
        project_dir: VfsPath,
        default_macro_expansion: bool,
    ) -> TestFixture {
        let (descriptor, _) = base.effective_descriptor();
        let config = base.config.clone();
        let workspace = descriptor.create_test_cargo_workspace(&project_dir.url());
        let stdlib = descriptor.stdlib();

        let vfs = Arc::new(Vfs::new());
        if let Some(stdlib) = &stdlib {
            stdlib.prebuilt().intern_into(&vfs);
        }
        let db = Arc::new(RoverDb::with_vfs(vfs.clone()));
        let library_roots: Vec<VfsPath> = workspace
            .iter()
            .flat_map(|ws| ws.packages())
            .filter(|pkg| pkg.origin() != PackageOrigin::Workspace)
            .flat_map(|pkg| {
                let url = pkg.content_root_url();
                let content_root = (!url.is_empty()).then(|| VfsPath::parse(url));
                content_root.into_iter().chain(pkg.additional_roots(&vfs))
            })
            .collect();
        db.set_source_root_classifier(move |_, path| {
            if library_roots.iter().any(|root| path.starts_with(root)) {
                SourceRootKind::Library
            } else {
                SourceRootKind::Workspace
            }
        });
        RsPsiManager::install(&db);
        register_stub_indexing(&db);
        if let Some(stdlib) = &stdlib {
            stdlib.prebuilt().mount(&db);
        }

        let code_insight_settings = Arc::new(RwLock::new(RsCodeInsightSettings::default()));
        db.register_service(code_insight_settings.clone());

        let project_settings = Arc::new(RustProjectSettingsService::default());
        db.register_service(project_settings.clone());
        let cargo_projects = Arc::new(TestCargoProjectsServiceImpl::new(
            vfs,
            project_settings,
            Arc::new(RsProjectTaskQueueService::default()),
            Arc::new(RecordingNotificationSink::default()),
        ));
        cargo_projects.subscribe(db.cargo_event_listener());
        db.register_service::<dyn CargoProjectsService>(cargo_projects.service().clone());
        db.register_service(cargo_projects.clone());
        match workspace {
            Some(workspace) => {
                cargo_projects.create_test_project(&project_dir, workspace, descriptor.rustc_info())
            }
            None => cargo_projects.remove_all_projects(),
        }

        let mut fixture = TestFixture {
            base,
            descriptor,
            hooks,
            db,
            cargo_projects,
            code_insight_settings,
            project_dir,
            editor: None,
            secondary_carets: Vec::new(),
            secondary_selections: Vec::new(),
            undo_manager: UndoManager::default(),
            unwrapper: None,
            _restore: Vec::new(),
            _features: Vec::new(),
        };
        let expansion = config.expand_macros.clone().or_else(|| {
            default_macro_expansion.then(|| {
                (
                    MacroExpansionScope::All,
                    fixture
                        .descriptor
                        .macro_expansion_caching_key()
                        .unwrap_or_default()
                        .to_owned(),
                )
            })
        });
        fixture.hooks.on_project_created(&fixture);
        if let Some((scope, cache_key)) = expansion {
            let _ = fixture
                .hooks
                .set_macro_expansion_scope(&fixture.db, scope, &cache_key);
        }
        fixture.set_up_mock_rustc_version(&config);
        fixture.set_up_mock_edition(&config);
        fixture.set_up_mock_cfg_options(&config);
        fixture.set_up_mock_cargo_features(&config);
        fixture.set_up_experimental_features(&config);
        fixture.set_up_excluded_paths(&config);
        if config.disabled_macro_expansion {
            let _ = fixture
                .hooks
                .set_macro_expansion_enabled(&fixture.db, false);
        }
        if config.dumb_mode == Some(true) {
            fixture.db.set_dumb_mode(true);
        }
        if let Some(forbidden) = config.ast_not_loaded.clone() {
            fixture.check_ast_not_loaded(move |path| forbidden(path));
        }
        for set_up in &config.set_up {
            set_up(&mut fixture);
        }
        fixture
    }

    fn set_up_mock_rustc_version(&mut self, config: &TestConfig) {
        if let Some(version) = &config.mock_rustc_version {
            let version = parse_mock_rustc_version(version);
            self._restore
                .push(self.cargo_projects.set_rustc_version(version));
        }
    }

    fn set_up_mock_edition(&mut self, config: &TestConfig) {
        let edition = config.edition.unwrap_or_else(default_edition_for_tests);
        self._restore.push(self.cargo_projects.set_edition(edition));
    }

    fn set_up_mock_cfg_options(&mut self, config: &TestConfig) {
        if config.cfg_options.is_empty() {
            return;
        }
        let mut options = CfgOptions::default();
        options
            .name_options
            .extend(config.cfg_options.iter().cloned());
        self._restore
            .push(self.cargo_projects.set_cfg_options(options));
    }

    fn set_up_mock_cargo_features(&mut self, config: &TestConfig) {
        if config.cargo_features.is_empty() {
            return;
        }
        let workspaces: Vec<CargoWorkspace> = self
            .cargo_projects
            .all_projects()
            .iter()
            .filter_map(|it| it.workspace().cloned())
            .collect();
        let features = parse_mock_cargo_features(&config.cargo_features, &workspaces);
        self._restore
            .push(self.cargo_projects.set_cargo_features(features));
    }

    fn set_up_experimental_features(&mut self, config: &TestConfig) {
        for (feature, enabled) in &config.experimental_features {
            self._features
                .push(Experiments::override_on_thread(feature, *enabled));
        }
        if config.test_wrapping != TestWrapping::None {
            self._features.push(Experiments::override_on_thread(
                RsExperiments::PROC_MACROS,
                true,
            ));
        }
    }

    fn set_up_excluded_paths(&mut self, config: &TestConfig) {
        if config.excluded_paths.is_empty() {
            return;
        }
        let mut settings = self.code_insight_settings.write();
        let mut paths = settings.excluded_paths();
        paths.extend(config.excluded_paths.iter().cloned());
        settings.set_excluded_paths(paths);
    }

    pub fn db(&self) -> &Arc<RoverDb> {
        &self.db
    }

    pub fn vfs(&self) -> &Arc<Vfs> {
        self.db.vfs()
    }

    pub fn hooks(&self) -> &Arc<dyn TestEngineHooks> {
        &self.hooks
    }

    pub fn config(&self) -> &TestConfig {
        &self.base.config
    }

    pub fn test_base(&self) -> &RsTestBase {
        &self.base
    }

    pub fn descriptor(&self) -> &ProjectDescriptor {
        &self.descriptor
    }

    pub fn cargo_projects(&self) -> &Arc<TestCargoProjectsServiceImpl> {
        &self.cargo_projects
    }

    pub fn code_insight_settings(&self) -> &Arc<RwLock<RsCodeInsightSettings>> {
        &self.code_insight_settings
    }

    /// The highlighting configuration of the test, from `@WithEnabledInspections` and
    /// `@BatchMode`.
    pub fn highlight_request(&self) -> HighlightRequest {
        HighlightRequest {
            annotators: Vec::new(),
            inspections: self.base.config.enabled_inspections.clone(),
            batch_mode: self.base.config.batch_mode,
            inspection_options: Vec::new(),
        }
    }

    /// The root directory of the project, `myFixture.findFileInTempDir(".")`.
    pub fn project_dir(&self) -> &VfsPath {
        &self.project_dir
    }

    /// The path of `relative` in the project directory.
    pub fn path(&self, relative: &str) -> VfsPath {
        self.project_dir.join(relative)
    }

    /// The file at `relative` in the project directory, `findFileInTempDir`.
    pub fn find_file_in_temp_dir(&self, relative: &str) -> Option<FileId> {
        self.vfs()
            .find_file(&self.path(relative))
            .map(|it| it.file_id())
    }

    /// `MacroExpansionManager.updateInUnitTestMode`; a no-op until macro expansion is wired.
    pub fn update_macro_expansions(&self) {
        let _ = self.hooks.update_macro_expansions(&self.db);
    }

    /// `checkAstNotLoaded`: loading the syntax tree of a file accepted by `forbidden` fails
    /// the test.
    pub fn check_ast_not_loaded(
        &self,
        forbidden: impl Fn(&VfsPath) -> bool + Send + Sync + 'static,
    ) {
        let vfs = self.vfs().clone();
        self.db.check_ast_not_loaded(move |file_id| {
            vfs.path(file_id).is_some_and(|path| forbidden(&path))
        });
    }

    /// `checkAstNotLoaded(VirtualFileFilter.NONE)`.
    pub fn allow_ast_loading(&self) {
        self.db.clear_ast_load_filter();
    }

    /// Creates or replaces a file of the project and returns its id.
    #[track_caller]
    pub fn write_file(&self, relative: &str, text: &str) -> FileId {
        let path = self.path(relative);
        let mut change = Change::new();
        change.set_file_text(path.clone(), text);
        self.db
            .apply_change(change)
            .unwrap_or_else(|error| panic!("cannot write {path}: {error}"));
        self.vfs()
            .file_id(&path)
            .expect("invariant: a written file is interned")
    }

    /// Writes `text` with its caret and selection markers removed and opens it in the editor,
    /// `myFixture.configureByText(name, text)`.
    #[track_caller]
    pub fn configure_by_text_named(&mut self, name: &str, text: &str) -> FileId {
        let extracted = extract_carets(text);
        let file_id = self.write_file(name, &extracted.text);
        self.open_editor(file_id, &extracted.carets);
        self.update_macro_expansions();
        file_id
    }

    /// `InlineFile(code, name)`: like [`TestFixture::configure_by_text_named`] after applying
    /// the test wrapping to `code`.
    #[track_caller]
    pub fn inline_file(&mut self, code: &str, name: &str) -> FileId {
        self.inline_file_with(code, name, str::to_owned)
    }

    /// Like [`TestFixture::inline_file`], transforming the wrapped code before configuring it,
    /// e.g. to turn highlighting comments into XML tags and strip them.
    #[track_caller]
    pub fn inline_file_with(
        &mut self,
        code: &str,
        name: &str,
        transform: impl FnOnce(&str) -> String,
    ) -> FileId {
        let (code, unwrapper) = self.base.config.test_wrapping.wrap_code(code);
        let file_id = self.configure_by_text_named(name, &transform(&code));
        self.unwrapper = unwrapper.map(|mut unwrapper| {
            unwrapper.init(self.editor_mut());
            unwrapper
        });
        file_id
    }

    /// `InlineFile(code)` with the default `main.rs` name.
    #[track_caller]
    pub fn inline_main(&mut self, code: &str) -> FileId {
        self.inline_file(code, "main.rs")
    }

    /// `configureByText(text)`: `InlineFile(text.trimIndent())`.
    #[track_caller]
    pub fn configure_by_text(&mut self, text: &str) -> FileId {
        self.inline_file(&trim_indent(text), "main.rs")
    }

    /// `FileTree.create(myFixture)`.
    #[track_caller]
    pub fn create_file_tree(&self, tree: &FileTree) -> TestProject {
        let project = tree.create(&self.db, &self.project_dir);
        self.update_macro_expansions();
        project
    }

    /// `FileTree.createAndOpenFileWithCaretMarker(myFixture)`.
    #[track_caller]
    pub fn create_and_open_file_with_caret_marker(&mut self, tree: &FileTree) -> TestProject {
        let project = self.create_file_tree(tree);
        self.configure_from_temp_project_file(project.file_with_caret());
        project
    }

    /// `configureByFileTree(text)`.
    #[track_caller]
    pub fn configure_by_file_tree(&mut self, text: &str) -> TestProject {
        self.create_and_open_file_with_caret_marker(&file_tree_from_text(text))
    }

    /// Opens a project file in the editor, moving its caret and selection markers into the
    /// editor, `myFixture.configureFromTempProjectFile`.
    #[track_caller]
    pub fn configure_from_temp_project_file(&mut self, relative: &str) -> FileId {
        let file_id = self
            .find_file_in_temp_dir(relative)
            .unwrap_or_else(|| panic!("Can't find `{relative}`"));
        let text = self
            .db
            .file_text(file_id)
            .unwrap_or_else(|| panic!("`{relative}` is not a file"));
        let extracted = extract_carets(&text);
        if extracted.text != *text {
            self.write_file(relative, &extracted.text);
        }
        self.open_editor(file_id, &extracted.carets);
        file_id
    }

    /// `openFileInEditor(file)` for any file, also outside of the project directory.
    pub fn open_file_id_in_editor(&mut self, file_id: FileId) {
        self.open_editor(file_id, &[]);
    }

    /// `openFileInEditor(path)`.
    #[track_caller]
    pub fn open_file_in_editor(&mut self, relative: &str) -> FileId {
        self.configure_from_temp_project_file(relative)
    }

    /// Opens `file_id` in the editor. Reopening the file of the current editor without explicit
    /// carets keeps the caret where the document change of the new text takes it, like the
    /// platform reusing the open editor.
    fn open_editor(&mut self, file_id: FileId, carets: &[CaretState]) {
        let previous = self
            .editor
            .as_ref()
            .filter(|editor| editor.file_id() == file_id && carets.is_empty())
            .map(|editor| (editor.text().to_owned(), editor.caret_offset()));
        let mut editor = Editor::for_file(&self.db, file_id)
            .unwrap_or_else(|| Editor::new(file_id, String::new()));
        if let Some(state) = carets.first() {
            if let Some(selection) = state.selection {
                editor.set_selection(selection.start(), selection.end());
            }
            if let Some(offset) = state.offset() {
                editor.move_caret_to_offset(offset);
            }
        } else if let Some((old_text, caret)) = previous {
            let offset = caret_after_text_replacement(&old_text, caret.into(), editor.text());
            editor.move_caret_to_offset(TextSize::new(
                u32::try_from(offset).expect("test texts are smaller than 4 GiB"),
            ));
        }
        self.secondary_carets = carets
            .iter()
            .skip(1)
            .filter_map(CaretState::offset)
            .map(|offset| editor.create_range_marker(TextRange::empty(offset)))
            .collect();
        self.secondary_selections = carets
            .iter()
            .skip(1)
            .filter_map(|it| it.selection)
            .map(|selection| editor.create_range_marker(selection))
            .collect();
        self.editor = Some(editor);
    }

    /// The offsets of all carets of the editor in document order, `caretModel.allCarets`.
    #[track_caller]
    pub fn all_caret_offsets(&self) -> Vec<TextSize> {
        let editor = self.editor();
        let mut offsets: Vec<TextSize> = std::iter::once(editor.caret_offset())
            .chain(
                self.secondary_carets
                    .iter()
                    .filter_map(|it| editor.marker_range(*it))
                    .map(|it| it.start()),
            )
            .collect();
        offsets.sort_unstable();
        offsets
    }

    /// The selections of all carets in document order, `selectionModel.blockSelectionStarts`
    /// and `blockSelectionEnds`.
    #[track_caller]
    pub fn all_selections(&self) -> Vec<TextRange> {
        let editor = self.editor();
        let mut selections: Vec<TextRange> = editor
            .selection_range()
            .into_iter()
            .chain(
                self.secondary_selections
                    .iter()
                    .filter_map(|it| editor.marker_range(*it)),
            )
            .collect();
        selections.sort_by_key(|it| (it.start(), it.end()));
        selections
    }

    /// `caretModel.removeSecondaryCarets()`.
    pub fn remove_secondary_carets(&mut self) {
        let carets = std::mem::take(&mut self.secondary_carets);
        let selections = std::mem::take(&mut self.secondary_selections);
        if let Some(editor) = self.editor.as_mut() {
            for marker in carets.into_iter().chain(selections) {
                editor.dispose_range_marker(marker);
            }
        }
    }

    /// `caretModel.runForEachCaret(action, reverseOrder = true)`: runs `action` with each caret
    /// in turn as the caret of the editor, from the last one in the document. The other carets
    /// follow the modifications of `action`.
    pub fn run_for_each_caret(&mut self, mut action: impl FnMut(&mut TestFixture)) {
        if self.secondary_carets.is_empty() {
            action(self);
            return;
        }
        let editor = self.editor_mut();
        let primary = editor.create_range_marker(TextRange::empty(editor.caret_offset()));
        let mut carets: Vec<RangeMarkerId> = std::iter::once(primary)
            .chain(std::mem::take(&mut self.secondary_carets))
            .collect();
        let editor = self.editor();
        carets.sort_by_key(|it| {
            std::cmp::Reverse(editor.marker_range(*it).map(|range| range.start()))
        });
        let primary_index = carets
            .iter()
            .position(|it| *it == primary)
            .expect("invariant: the primary caret is among the carets");
        for index in 0..carets.len() {
            let editor = self.editor_mut();
            let Some(range) = editor.marker_range(carets[index]) else {
                continue;
            };
            editor.move_caret_to_offset(range.start());
            action(self);
            let editor = self.editor_mut();
            editor.dispose_range_marker(carets[index]);
            carets[index] = editor.create_range_marker(TextRange::empty(editor.caret_offset()));
        }
        let primary = carets.remove(primary_index);
        let editor = self.editor_mut();
        if let Some(range) = editor.marker_range(primary) {
            editor.move_caret_to_offset(range.start());
        }
        editor.dispose_range_marker(primary);
        self.secondary_carets = carets;
    }

    /// `caretModel.addCaret(offset)` without making the new caret primary.
    pub fn add_secondary_caret(&mut self, offset: TextSize) {
        let editor = self.editor_mut();
        let marker = editor.create_range_marker(TextRange::empty(offset));
        self.secondary_carets.push(marker);
    }

    /// Whether a file is open in the editor.
    pub fn has_editor(&self) -> bool {
        self.editor.is_some()
    }

    #[track_caller]
    pub fn editor(&self) -> &Editor {
        self.editor
            .as_ref()
            .expect("no file is open in the editor; configure one first")
    }

    #[track_caller]
    pub fn editor_mut(&mut self) -> &mut Editor {
        self.editor
            .as_mut()
            .expect("no file is open in the editor; configure one first")
    }

    /// Runs `f` with the database and the editor, the shape of most hook calls.
    #[track_caller]
    pub fn with_editor<R>(&mut self, f: impl FnOnce(&RoverDb, &mut Editor) -> R) -> R {
        let db = self.db.clone();
        f(&db, self.editor_mut())
    }

    /// The file open in the editor, `myFixture.file`.
    #[track_caller]
    pub fn file_id(&self) -> FileId {
        self.editor().file_id()
    }

    /// The path of the open file.
    #[track_caller]
    pub fn file_path(&self) -> VfsPath {
        self.db
            .file_path(self.file_id())
            .expect("invariant: an open file has a path")
    }

    /// The current text of the open file.
    #[track_caller]
    pub fn file_text(&self) -> String {
        self.editor().text().to_owned()
    }

    pub fn caret_offset(&self) -> TextSize {
        self.editor().caret_offset()
    }

    /// The line comment prefix of the open file, `LanguageCommenters...lineCommentPrefix`.
    pub fn comment_prefix(&self) -> &'static str {
        match self
            .editor
            .as_ref()
            .and_then(|it| self.db.file_path(it.file_id()))
        {
            Some(path) if path.extension() == Some("toml") => "#",
            _ => "//",
        }
    }

    /// All `marker` markers of the open file, e.g. `^` for `//^`.
    pub fn find_markers(&self, marker: &str) -> Vec<LineMarker> {
        find_line_markers(self.editor().text(), marker, self.comment_prefix())
    }

    /// The single `marker` marker of the open file.
    #[track_caller]
    pub fn find_marker(&self, marker: &str) -> LineMarker {
        find_single_line_marker(self.editor().text(), marker, self.comment_prefix())
    }

    /// Commits the editor's modifications to the database. An unmodified editor of a file that
    /// an action moved or deleted has nothing to commit.
    #[track_caller]
    pub fn commit_editor(&mut self) {
        let db = self.db.clone();
        if let Some(editor) = self.editor.as_mut() {
            if db.file_text(editor.file_id()).is_none() && !editor.document().is_modified() {
                return;
            }
            editor
                .commit(&db)
                .unwrap_or_else(|error| panic!("cannot commit the editor: {error}"));
        }
    }

    /// Runs `f` as a command of the group `group_id`, recording its change of the editor
    /// document in the undo history.
    #[track_caller]
    pub fn execute_command<R>(
        &mut self,
        group_id: Option<CommandGroupId>,
        f: impl FnOnce(&mut TestFixture) -> R,
    ) -> R {
        let before = EditorState::of(self.editor());
        let result = f(self);
        if let Some(editor) = &self.editor {
            let after = EditorState::of(editor);
            self.undo_manager.command_finished(group_id, before, after);
        }
        result
    }

    /// `myFixture.type(text)`: types `text` char by char, each char a command of the typing
    /// group of the document.
    #[track_caller]
    pub fn type_text(&mut self, text: &str) {
        let hooks = self.hooks.clone();
        for c in text.chars() {
            let group_id = CommandGroupId::Typing(self.file_id());
            self.execute_command(Some(group_id), |fixture| {
                fixture.with_editor(|db, editor| {
                    expect_hook(hooks.type_text(db, editor, c.encode_utf8(&mut [0; 4])))
                })
            });
        }
    }

    /// `$Undo`: reverts the last undoable group of the editor document, restoring the caret and
    /// the selection it started with. Does nothing when there is nothing to undo.
    #[track_caller]
    pub fn undo(&mut self) {
        let file = self.file_id();
        if let Some(state) = self.undo_manager.undo(file) {
            self.restore_editor_state(&state);
        }
    }

    /// `$Redo`: repeats the last undone group of the editor document.
    #[track_caller]
    pub fn redo(&mut self) {
        let file = self.file_id();
        if let Some(state) = self.undo_manager.redo(file) {
            self.restore_editor_state(&state);
        }
    }

    #[track_caller]
    fn restore_editor_state(&mut self, state: &EditorState) {
        let editor = self.editor_mut();
        let edit = text_diff(editor.text(), &state.text);
        editor
            .apply_edit(&edit)
            .unwrap_or_else(|error| panic!("cannot restore the editor text: {error:?}"));
        editor.move_caret_to_offset(state.caret);
        match state.selection {
            Some(selection) => editor.set_selection(selection.start(), selection.end()),
            None => editor.remove_selection(),
        }
        self.commit_editor();
    }

    /// Removes the test wrapping attributes from the editor, `testWrappingUnwrapper.unwrap()`.
    pub fn unwrap_test_wrapping(&mut self) {
        if let Some(unwrapper) = self.unwrapper.take() {
            unwrapper.unwrap(self.editor_mut());
        }
    }

    pub fn is_wrapping_active(&self) -> bool {
        self.unwrapper.is_some()
    }

    /// The text and carets of the editor rendered with markers.
    pub fn editor_text_with_carets(&self, with_caret: bool, with_selection: bool) -> String {
        let editor = self.editor();
        let state = CaretState {
            caret: with_caret.then(|| editor.caret_offset()),
            selection: if with_selection {
                editor.selection_range()
            } else {
                None
            },
        };
        render_carets(editor.text(), &[state])
    }

    /// `myFixture.checkResult(text)`: compares the editor text with `expected`, and the caret
    /// and selection when `expected` has markers.
    #[track_caller]
    pub fn check_result(&mut self, expected: &str) {
        let (expected, actual) = self.rendered_result(expected);
        assert!(
            expected == actual,
            "text differs\n--- expected\n{expected}\n--- actual\n{actual}\n---"
        );
    }

    /// `myFixture.checkResultByFile(path, ignoreTrailingWhitespace = true)` with the contents
    /// `expected` of the file: like [`TestFixture::check_result`], but strips the whitespace at
    /// the ends of lines that doesn't precede a caret.
    #[track_caller]
    pub fn check_result_stripping_trailing_spaces(&mut self, expected: &str) {
        let strip = |text: &str| {
            text.split('\n')
                .map(str::trim_end)
                .collect::<Vec<_>>()
                .join("\n")
        };
        let (expected, actual) = self.rendered_result(expected);
        let (expected, actual) = (strip(&expected), strip(&actual));
        assert!(
            expected == actual,
            "text differs\n--- expected\n{expected}\n--- actual\n{actual}\n---"
        );
    }

    /// The expected and the actual editor text, both with the caret and selection markers
    /// `expected` has.
    fn rendered_result(&mut self, expected: &str) -> (String, String) {
        self.commit_editor();
        let expected = convert_line_separators(&replace_caret_marker(expected));
        let extracted = extract_carets(&expected);
        if extracted.carets.len() > 1 {
            let carets: Vec<CaretState> = self
                .all_caret_offsets()
                .into_iter()
                .map(|offset| CaretState {
                    caret: Some(offset),
                    selection: None,
                })
                .collect();
            let actual = render_carets(self.editor().text(), &carets);
            let expected = render_carets(
                &extracted.text,
                &extracted
                    .carets
                    .iter()
                    .map(|it| CaretState {
                        caret: it.offset(),
                        selection: None,
                    })
                    .collect::<Vec<_>>(),
            );
            return (expected, actual);
        }
        let has_caret = has_caret_marker(&expected);
        let has_selection = extracted.selection().is_some();
        let expected = render_carets(
            &extracted.text,
            &[CaretState {
                caret: if has_caret {
                    extracted.carets.first().and_then(|it| it.caret)
                } else {
                    None
                },
                selection: extracted.selection(),
            }],
        );
        let actual = self.editor_text_with_carets(has_caret, has_selection);
        (expected, actual)
    }

    /// `myFixture.checkResult(path, text, stripTrailingSpaces = true)`.
    #[track_caller]
    pub fn check_result_in_file(&mut self, relative: &str, expected: &str) {
        let file_id = self
            .find_file_in_temp_dir(relative)
            .unwrap_or_else(|| panic!("No file at {relative}"));
        if self
            .editor
            .as_ref()
            .is_some_and(|it| it.file_id() == file_id)
        {
            self.check_result(expected);
            return;
        }
        let actual = self.db.file_text(file_id).unwrap_or_default();
        let strip = |text: &str| {
            convert_line_separators(text)
                .lines()
                .map(str::trim_end)
                .collect::<Vec<_>>()
                .join("\n")
        };
        let expected = strip(&extract_carets(&replace_caret_marker(expected)).text);
        let actual = strip(&actual);
        assert!(
            expected.trim_end() == actual.trim_end(),
            "{relative} differs\n--- expected\n{expected}\n--- actual\n{actual}\n---"
        );
    }

    /// `FileTree.check(myFixture)`.
    #[track_caller]
    pub fn check_file_tree(&mut self, tree: &FileTree) {
        self.commit_editor();
        for (path, text) in tree.files() {
            match text {
                None => {
                    assert!(
                        self.find_file_in_temp_dir(&path).is_some(),
                        "No file at {path}"
                    );
                }
                Some(text) => self.check_result_in_file(&path, text),
            }
        }
        let has_symlinks = tree
            .root
            .children
            .values()
            .any(|it| matches!(it, Entry::Symlink(_)));
        assert!(!has_symlinks, "Symlink comparison is not supported!");
    }

    /// The range of `text` in the open file, for assertions.
    #[track_caller]
    pub fn range_of(&self, text: &str) -> TextRange {
        let start = self
            .editor()
            .text()
            .find(text)
            .unwrap_or_else(|| panic!("`{text}` is not in the open file"));
        TextRange::at(TextSize::from(start as u32), TextSize::of(text))
    }
}

/// Where a caret at `caret` of `old_text` ends up when the document is reloaded with `new_text`
/// (`DocumentImpl.replaceText`). The change is narrowed to the differing middle: carets in front
/// of it stay, carets behind it shift, and carets inside it keep their column on the line the
/// line diff of the changed fragments maps their line to (`CaretImpl.PositionMarker`).
fn caret_after_text_replacement(old_text: &str, caret: usize, new_text: &str) -> usize {
    let prefix: usize = old_text
        .chars()
        .zip(new_text.chars())
        .take_while(|(old, new)| old == new)
        .map(|(it, _)| it.len_utf8())
        .sum();
    let suffix: usize = old_text[prefix..]
        .chars()
        .rev()
        .zip(new_text[prefix..].chars().rev())
        .take_while(|(old, new)| old == new)
        .map(|(it, _)| it.len_utf8())
        .sum();
    let old_end = old_text.len() - suffix;
    let new_end = new_text.len() - suffix;
    if caret <= prefix {
        return caret;
    }
    if caret >= old_end {
        return caret - old_end + new_end;
    }
    let start_line = old_text[..prefix].matches('\n').count();
    let before = &old_text[..caret];
    let relative_line = before.matches('\n').count() - start_line;
    let column = before
        .rsplit('\n')
        .next()
        .unwrap_or_default()
        .chars()
        .count();
    let old_lines: Vec<&str> = old_text[prefix..old_end].split('\n').collect();
    let new_lines: Vec<&str> = new_text[prefix..new_end].split('\n').collect();
    let mut translated = relative_line as isize;
    for change in line_changes(&old_lines, &new_lines) {
        if relative_line < change.old_start {
            break;
        }
        if relative_line >= change.old_start + change.deleted {
            translated += change.inserted as isize - change.deleted as isize;
        } else {
            let delta = change.inserted.min(relative_line - change.old_start);
            translated = (change.new_start + delta) as isize;
            break;
        }
    }
    let lines: Vec<&str> = new_text.split('\n').collect();
    let line = (start_line as isize + translated).clamp(0, lines.len() as isize - 1) as usize;
    let line_start: usize = lines[..line].iter().map(|it| it.len() + 1).sum();
    let text = lines[line];
    line_start
        + text
            .char_indices()
            .nth(column)
            .map_or(text.len(), |(at, _)| at)
}

/// A hunk of a line diff: `deleted` old lines from `old_start` replaced with `inserted` new lines
/// from `new_start`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LineChange {
    old_start: usize,
    deleted: usize,
    new_start: usize,
    inserted: usize,
}

/// The hunks turning `old` into `new` around their longest common subsequence, `Diff.buildChanges`.
fn line_changes(old: &[&str], new: &[&str]) -> Vec<LineChange> {
    let (n, m) = (old.len(), new.len());
    let mut lcs = vec![vec![0usize; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            lcs[i][j] = if old[i] == new[j] {
                lcs[i + 1][j + 1] + 1
            } else {
                lcs[i + 1][j].max(lcs[i][j + 1])
            };
        }
    }
    let matches = |i: usize, j: usize| i < n && j < m && old[i] == new[j];
    let mut changes = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < n || j < m {
        if matches(i, j) {
            i += 1;
            j += 1;
            continue;
        }
        let (old_start, new_start) = (i, j);
        while (i < n || j < m) && !matches(i, j) {
            if j < m && (i == n || lcs[i][j + 1] >= lcs[i + 1][j]) {
                j += 1;
            } else {
                i += 1;
            }
        }
        changes.push(LineChange {
            old_start,
            deleted: i - old_start,
            new_start,
            inserted: j - new_start,
        });
    }
    changes
}

impl Drop for TestFixture {
    fn drop(&mut self) {
        let hooks = self.hooks.clone();
        let fixture = &*self;
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            hooks.on_project_disposed(fixture)
        }));
    }
}

impl fmt::Debug for TestFixture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TestFixture")
            .field("descriptor", &self.descriptor)
            .field("db", &self.db)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use rover_base::openapiext::Testmark;

    use super::*;
    use crate::util::expect_panic;

    static FIXTURE_MARK: Testmark = Testmark::new("FixtureMark");

    #[test]
    fn default_project() {
        RsTestBase::new().run(|fixture| {
            let projects = fixture.cargo_projects().all_projects();
            assert_eq!(projects.len(), 1);
            let ws = projects[0].workspace().unwrap();
            let pkg = ws.find_package_by_name("test-package", None).unwrap();
            assert_eq!(pkg.edition(), default_edition_for_tests());
            assert!(fixture.db().cargo_projects().is_some());

            let file = fixture.inline_main("fn main() { foo/*caret*/(); }\n//^\n");
            assert_eq!(fixture.file_text(), "fn main() { foo(); }\n//^\n");
            assert_eq!(fixture.caret_offset(), TextSize::from(15));
            assert_eq!(fixture.file_path(), VfsPath::new_memory("/src/main.rs"));
            assert_eq!(fixture.find_marker("^").offset, TextSize::from(2));
            assert_eq!(fixture.db().source_root(file), SourceRootKind::Workspace);
            fixture.check_result("fn main() { foo<caret>(); }\n//^\n");
            fixture.check_result("fn main() { foo(); }\n//^\n");
            let message = expect_panic(|| {
                let mut copy = RsTestBase::new().set_up();
                copy.inline_main("a<caret>b");
                copy.check_result("<caret>ab");
            });
            assert!(message.starts_with("text differs"), "{message}");
        });
    }

    #[test]
    fn with_stdlib_project() {
        let base = RsTestBase::new().descriptor(ProjectDescriptor::WithStdlib);
        if let Some(reason) = base.skip_test_reason() {
            eprintln!("skipping: {reason}");
            return;
        }
        base.run(|fixture| {
            let ws = fixture.cargo_projects().all_projects()[0]
                .workspace()
                .cloned()
                .unwrap();
            let core = ws.find_package_by_name("core", Some(true)).unwrap();
            let main = fixture.inline_main("struct Local;");
            assert_eq!(fixture.db().source_root(main), SourceRootKind::Workspace);
            let index = &rover_core::stubs::stub_indexing::RS_NAMED_ELEMENT_INDEX;
            let options = fixture.db().stub_index_get(
                index,
                &SmolStr::new("Option"),
                &rover_db::GlobalSearchScope::All,
            );
            let (option_file, _) = options
                .iter()
                .copied()
                .find(|(file, _)| {
                    fixture
                        .db()
                        .file_path(*file)
                        .is_some_and(|it| it.as_str().ends_with("core/src/option.rs"))
                })
                .expect("`Option` of core is indexed");
            assert!(
                fixture
                    .db()
                    .file_path(option_file)
                    .unwrap()
                    .starts_with(&VfsPath::parse(core.content_root_url()))
            );
            assert_eq!(
                fixture.db().source_root(option_file),
                SourceRootKind::Library
            );
            let project_only = fixture.db().stub_index_get(
                index,
                &SmolStr::new("Option"),
                &rover_db::GlobalSearchScope::Project,
            );
            assert!(project_only.is_empty());
            let local = fixture.db().stub_index_get(
                index,
                &SmolStr::new("Local"),
                &rover_db::GlobalSearchScope::Project,
            );
            assert_eq!(local, [(main, local[0].1)]);
        });
    }

    #[test]
    fn empty_project() {
        RsTestBase::new()
            .descriptor(ProjectDescriptor::Empty)
            .run(|fixture| {
                assert!(fixture.cargo_projects().all_projects().is_empty());
            });
    }

    #[test]
    fn mocked_settings() {
        let build_scripts_by_default =
            Experiments::is_feature_enabled(RsExperiments::EVALUATE_BUILD_SCRIPTS);
        RsTestBase::new()
            .edition(Edition::Edition2015)
            .cfg_options(&["intellij_rust"])
            .mock_rustc_version("1.48.0-nightly")
            .experimental_feature(
                RsExperiments::EVALUATE_BUILD_SCRIPTS,
                !build_scripts_by_default,
            )
            .without_experimental_feature(RsExperiments::PROC_MACROS)
            .with_excluded_path_only_methods("std::foo::Bar", true)
            .run(|fixture| {
                let project = fixture.cargo_projects().all_projects()[0].clone();
                let ws = project.workspace().unwrap();
                let pkg = ws.find_package_by_name("test-package", None).unwrap();
                assert_eq!(pkg.edition(), Edition::Edition2015);
                assert!(ws.cfg_options().is_name_enabled("intellij_rust"));
                assert!(ws.cfg_options().is_name_enabled("unix"));
                let version = project.rustc_info().unwrap().version.clone().unwrap();
                assert_eq!(version.semver, "1.48.0".parse_semver());
                assert_eq!(version.channel, RustChannel::Nightly);
                assert_eq!(
                    Experiments::is_feature_enabled(RsExperiments::EVALUATE_BUILD_SCRIPTS),
                    !build_scripts_by_default
                );
                assert!(!Experiments::is_feature_enabled(RsExperiments::PROC_MACROS));
                let excluded = fixture.code_insight_settings().read().excluded_paths();
                assert!(
                    excluded.contains(&ExcludedPath::new("std::foo::Bar", ExclusionType::Methods))
                );
            });
        assert_eq!(
            Experiments::is_feature_enabled(RsExperiments::EVALUATE_BUILD_SCRIPTS),
            build_scripts_by_default
        );
    }

    #[test]
    fn mocked_cargo_features() {
        RsTestBase::new()
            .cargo_features(&["foo", "bar = [foo]", "unknown/baz"])
            .run(|fixture| {
                let ws = fixture.cargo_projects().all_projects()[0]
                    .workspace()
                    .cloned()
                    .unwrap();
                let pkg = ws.find_package_by_name("test-package", None).unwrap();
                let features = pkg.raw_features();
                assert_eq!(features.get("foo"), Some(&Vec::new()));
                assert_eq!(features.get("bar"), Some(&vec!["foo".to_owned()]));
                assert_eq!(features.len(), 2);
            });
    }

    #[test]
    fn mock_rustc_version_channels() {
        assert_eq!(
            parse_mock_rustc_version("1.36.0").channel,
            RustChannel::Stable
        );
        assert_eq!(
            parse_mock_rustc_version("1.36.0-beta.2").channel,
            RustChannel::Beta
        );
        assert_eq!(
            parse_mock_rustc_version("1.36.0-dev").channel,
            RustChannel::Default
        );
        let message = expect_panic(|| {
            parse_mock_rustc_version("1.36");
        });
        assert!(message.contains("should match"), "{message}");
    }

    #[test]
    fn dumb_mode() {
        RsTestBase::new().with_dumb_mode().run(|fixture| {
            assert!(fixture.db().is_dumb_mode());
            fixture.inline_main("struct S;");
            let result = fixture.db().try_stub_index_get(
                &rover_core::stubs::stub_indexing::RS_NAMED_ELEMENT_INDEX,
                &SmolStr::new("S"),
                &rover_db::GlobalSearchScope::All,
            );
            assert!(result.is_err());
        });
        RsTestBase::new().run(|fixture| {
            assert!(!fixture.db().is_dumb_mode());
            fixture.inline_main("struct S;");
            let result = fixture.db().stub_index_get(
                &rover_core::stubs::stub_indexing::RS_NAMED_ELEMENT_INDEX,
                &SmolStr::new("S"),
                &rover_db::GlobalSearchScope::All,
            );
            assert_eq!(result.len(), 1);
        });
    }

    #[test]
    fn ast_not_loaded() {
        RsTestBase::new().run(|fixture| {
            let project = fixture.configure_by_file_tree(
                "//- main.rs\nmod foo;\nfn main() { /*caret*/ }\n//- foo.rs\npub struct Foo;\n",
            );
            let caret_file = project.file_with_caret().to_owned();
            fixture.check_ast_not_loaded(move |path| !path.as_str().ends_with(&caret_file));
            let foo = project.file(fixture.vfs(), "foo.rs");
            let main = fixture.file_id();
            assert!(fixture.db().parse_rust_file(main).is_some());
            assert!(fixture.db().file_stub(foo).is_some());
            let message = expect_panic(|| {
                fixture.db().parse_rust_file(foo);
            });
            assert!(
                message.starts_with("Access to tree elements not allowed"),
                "{message}"
            );
            fixture.allow_ast_loading();
            assert!(fixture.db().parse_rust_file(foo).is_some());
        });
        let message = expect_panic(|| {
            RsTestBase::new()
                .check_ast_not_loaded(|path| path.as_str().ends_with("lib.rs"))
                .run(|fixture| {
                    let lib = fixture.write_file("lib.rs", "fn f() {}");
                    fixture.db().rust_syntax(lib);
                });
        });
        assert!(message.contains("memory:///src/lib.rs"), "{message}");
    }

    #[test]
    fn testmarks() {
        RsTestBase::new()
            .check_testmark_hit(&FIXTURE_MARK)
            .run(|_| FIXTURE_MARK.hit());
        RsTestBase::new()
            .check_testmark_not_hit(&FIXTURE_MARK)
            .run(|_| {});
        let message = expect_panic(|| {
            RsTestBase::new()
                .check_testmark_hit(&FIXTURE_MARK)
                .run(|_| {})
        });
        assert_eq!(message, "Testmark `FixtureMark` not hit");
        let message = expect_panic(|| {
            RsTestBase::new()
                .check_testmark_not_hit(&FIXTURE_MARK)
                .run(|_| FIXTURE_MARK.hit())
        });
        assert!(
            message.starts_with("Testmark `FixtureMark` hit at"),
            "{message}"
        );
    }

    #[test]
    fn both_editions() {
        let editions = std::sync::Mutex::new(Vec::new());
        RsTestBase::new().both_editions().run(|fixture| {
            let ws = fixture.cargo_projects().all_projects()[0]
                .workspace()
                .cloned()
                .unwrap();
            let edition = ws
                .find_package_by_name("test-package", None)
                .unwrap()
                .edition();
            editions.lock().unwrap().push(edition);
        });
        assert_eq!(
            *editions.lock().unwrap(),
            [Edition::Edition2015, Edition::Edition2018]
        );
        let message = expect_panic(|| {
            RsTestBase::new()
                .both_editions()
                .edition(Edition::Edition2021)
                .run(|_| {})
        });
        assert_eq!(
            message,
            "Can't mix `BothEditions` and `MockEdition` annotations"
        );
    }

    #[test]
    fn skip_reasons() {
        let skipped = RsTestBase::new()
            .test_wrapping(TestWrapping::AttrMacroAsIsAtCaret)
            .skip_test_wrapping();
        assert_eq!(
            skipped.skip_test_reason().as_deref(),
            Some("this test is marked to skip the wrapping `ATTR_MACRO_AS_IS_AT_CARET`")
        );
        let not_skipped = RsTestBase::new()
            .test_wrapping(TestWrapping::AttrMacroAsIsAtCaret)
            .skip_test_wrappings(&[TestWrapping::AttrMacroAsIsAllItems]);
        assert_eq!(
            not_skipped.effective_descriptor(),
            (ProjectDescriptor::WithProcMacros, false)
        );
        // Without rustc info the version requirements are not checked.
        assert_eq!(
            RsTestBase::new()
                .min_rustc_version("99.0.0")
                .skip_test_reason(),
            None
        );
        let ran = std::sync::atomic::AtomicBool::new(false);
        RsTestBase::new()
            .named("test skipped")
            .descriptor(ProjectDescriptor::WithStdlibWithSymlink)
            .run(|_| ran.store(true, std::sync::atomic::Ordering::SeqCst));
        assert_eq!(
            ran.load(std::sync::atomic::Ordering::SeqCst),
            std::env::var_os("RUST_SRC_WITH_SYMLINK").is_some()
        );
    }

    #[test]
    fn selection_in_editor() {
        let mut fixture = RsTestBase::new().set_up();
        fixture.inline_main("fn main() { <selection>1 + 2</selection>; }");
        assert_eq!(fixture.editor().selected_text(), Some("1 + 2"));
        fixture.check_result("fn main() { <selection>1 + 2<caret></selection>; }");
    }

    #[test]
    fn file_tree_check() {
        RsTestBase::new().run(|fixture| {
            fixture.configure_by_file_tree(
                "//- main.rs\nfn main() {<caret>}\n//- a/b.rs\nfn b() {}\n",
            );
            fixture
                .editor_mut()
                .insert_string(TextSize::from(11), " 1 ")
                .unwrap();
            fixture.check_file_tree(&file_tree_from_text(
                "//- main.rs\nfn main() {<caret> 1 }\n//- a/b.rs\nfn b() {}\n",
            ));
            file_tree_from_text("//- main.rs\nfn main() { 1 }\n//- a/b.rs\nfn b() {}\n")
                .assert_equals(fixture.db(), fixture.project_dir());
        });
    }

    #[test]
    fn caret_after_text_replacement_outside_of_the_change() {
        let old = "fn a() {}\nfn b() {}\n";
        let new = "fn a() {}\nfn bc() {}\n";
        assert_eq!(caret_after_text_replacement(old, 3, new), 3);
        assert_eq!(caret_after_text_replacement(old, 19, new), 20);
    }

    #[test]
    fn caret_after_text_replacement_keeps_the_line_and_column() {
        let old = "macro_rules! test {\n\n}\n\n//EOF\n";
        let new = "use test::{\n    test\n};\n\n//EOF\n";
        assert_eq!(caret_after_text_replacement(old, 17, new), 11);
        let old = "struct S;\nfn foo() {\n\n}\n";
        let new = "struct S;\nmod m {}\nfn foo() {\n\n}\n";
        assert_eq!(caret_after_text_replacement(old, 13, new), 22);
    }

    #[test]
    fn line_changes_around_common_lines() {
        assert_eq!(
            line_changes(&["a", "b", "c"], &["b", "x", "c", "d"]),
            vec![
                LineChange {
                    old_start: 0,
                    deleted: 1,
                    new_start: 0,
                    inserted: 0
                },
                LineChange {
                    old_start: 2,
                    deleted: 0,
                    new_start: 1,
                    inserted: 1
                },
                LineChange {
                    old_start: 3,
                    deleted: 0,
                    new_start: 3,
                    inserted: 1
                },
            ]
        );
    }
}
