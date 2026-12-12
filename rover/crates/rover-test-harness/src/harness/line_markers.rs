//! Line marker test bases for Rust files and `Cargo.toml`.

use rover_base::text::TextSize;
use rover_cargo::project::workspace::{FeatureState, Package, PackageOrigin};
use rover_ide::docs::with_external_documentation_base_url;

use crate::file_tree::file_tree;
use crate::fixture::{RsTestBase, TestFixture};
use crate::hooks::expect_hook;
use crate::util::{single_project, workspace_or_fail};

test_base!(
    /// `RsLineMarkerProviderTestBase` with `LineMarkerTestHelper`: lines end with
    /// `// - tooltip1,tooltip2` for the expected gutter markers.
    RsLineMarkerProviderTestBase {}
);

impl Default for RsLineMarkerProviderTestBase {
    fn default() -> Self {
        RsLineMarkerProviderTestBase::new()
    }
}

/// The `(line, tooltip)` pairs of `// - a,b` comments, sorted.
pub fn expected_line_markers(text: &str, comment_prefix: &str) -> Vec<(usize, String)> {
    let marker = format!("{comment_prefix} - ");
    let mut result: Vec<(usize, String)> = text
        .split('\n')
        .enumerate()
        .filter_map(|(index, line)| {
            let at = line.find(&marker)?;
            Some(
                line[at + marker.len()..]
                    .trim()
                    .split(',')
                    .map(|it| (index, it.to_owned()))
                    .collect::<Vec<_>>(),
            )
        })
        .flatten()
        .collect();
    result.sort();
    result
}

fn join_markers(markers: &[(usize, String)]) -> String {
    markers
        .iter()
        .map(|(line, tooltip)| format!("({line}, {tooltip})"))
        .collect::<Vec<_>>()
        .join(" | ")
}

impl RsLineMarkerProviderTestBase {
    pub fn new() -> RsLineMarkerProviderTestBase {
        RsLineMarkerProviderTestBase {
            base: RsTestBase::new(),
        }
    }

    #[track_caller]
    fn check(fixture: &mut TestFixture) {
        Self::check_with_method_separators(fixture, None);
    }

    #[track_caller]
    fn check_with_method_separators(
        fixture: &mut TestFixture,
        show_method_separators: Option<bool>,
    ) {
        fixture.update_macro_expansions();
        let text = fixture.file_text();
        let expected = expected_line_markers(&text, fixture.comment_prefix());
        let line_index = rover_base::text::LineIndex::new(&text);
        let line_of =
            |offset: TextSize| line_index.line_col(offset).map_or(0, |it| it.line as usize);
        let markers = expect_hook(
            fixture
                .hooks()
                .line_markers(fixture.db(), fixture.file_id()),
        );
        let mut actual: Vec<(usize, String)> = markers
            .iter()
            .map(|it| {
                (
                    line_of(it.range.start()),
                    it.tooltip.clone().unwrap_or_else(|| "null".to_owned()),
                )
            })
            .collect();
        if let Some(show_method_separators) = show_method_separators {
            let separators = expect_hook(fixture.hooks().method_line_separators(
                fixture.db(),
                fixture.file_id(),
                show_method_separators,
            ));
            actual.extend(
                separators
                    .iter()
                    .map(|it| (line_of(it.start()), "null".to_owned())),
            );
        }
        actual.sort();
        assert_eq!(join_markers(&expected), join_markers(&actual));
    }

    /// `doTestByText(source)`, configured as `lib.rs`.
    #[track_caller]
    pub fn do_test_by_text(&self, source: &str) {
        self.base.run(|fixture| {
            fixture.configure_by_text_named("lib.rs", source);
            Self::check(fixture);
        });
    }

    /// `RsMethodLineSeparatorProviderTest.doTest(source, showMethodSeparator)`: `doTestByText`
    /// with `DaemonCodeAnalyzerSettings.SHOW_METHOD_SEPARATORS` set to `show_method_separators`.
    #[track_caller]
    pub fn do_method_separator_test(&self, source: &str, show_method_separators: bool) {
        self.base.run(|fixture| {
            fixture.configure_by_text_named("lib.rs", source);
            Self::check_with_method_separators(fixture, Some(show_method_separators));
        });
    }

    /// `RsImplsLineMarkerProviderTest.doPopupTest(code, expectedItems)`: `InlineFile(code)`, then
    /// the navigation handler of the first gutter at the caret must render `expected_items`.
    #[track_caller]
    pub fn do_popup_test(&self, code: &str, expected_items: &[&str]) {
        self.base.run(|fixture| {
            fixture.inline_main(code);
            let caret = fixture.caret_offset();
            let markers = expect_hook(
                fixture
                    .hooks()
                    .line_markers(fixture.db(), fixture.file_id()),
            );
            let index = markers
                .iter()
                .position(|it| it.range.start() <= caret && caret <= it.range.end())
                .expect("no gutter at the caret");
            let rendered_impls = expect_hook(fixture.hooks().line_marker_rendered_impls(
                fixture.db(),
                fixture.file_id(),
                index,
            ));
            assert_eq!(expected_items, rendered_impls);
        });
    }

    /// `doTestByFileTree(filePath, builder)`.
    #[track_caller]
    pub fn do_test_by_file_tree(
        &self,
        file_path: &str,
        build: impl Fn(&mut crate::file_tree::FileTreeBuilder),
    ) {
        let tree = file_tree(build);
        self.base.run(|fixture| {
            fixture.create_file_tree(&tree);
            fixture.configure_from_temp_project_file(file_path);
            Self::check(fixture);
        });
    }

    /// `CargoFeatureLineMarkerProviderTest.doTest(featureName, source)`: `doTestByFileTree` on a
    /// workspace package with the manifest `source` and an optional dependency `foo`, then the
    /// navigation handler of the first `Toggle feature `featureName`` marker must flip the state
    /// of the feature in the workspace package.
    #[track_caller]
    pub fn do_cargo_feature_toggle_test(&self, feature_name: &str, source: &str) {
        let tree = file_tree(|b| {
            b.toml("Cargo.toml", source);
            b.dir("src", |b| {
                b.rust("lib.rs", "");
            });
            b.dir("foo", |b| {
                b.toml(
                    "Cargo.toml",
                    r#"
                    [package]
                    name = "foo"
                    version = "0.1.0"
                    authors = []
                "#,
                );
                b.dir("src", |b| {
                    b.rust("lib.rs", "");
                });
            });
        });
        self.base.run(|fixture| {
            fixture.create_file_tree(&tree);
            fixture.configure_from_temp_project_file("Cargo.toml");
            Self::check(fixture);

            let before_state = workspace_feature_state(fixture, feature_name);
            let tooltip = format!("Toggle feature `{feature_name}`");
            let markers = expect_hook(
                fixture
                    .hooks()
                    .line_markers(fixture.db(), fixture.file_id()),
            );
            let index = markers
                .iter()
                .position(|it| {
                    it.tooltip
                        .as_deref()
                        .is_some_and(|it| it.contains(&tooltip))
                })
                .unwrap_or_else(|| panic!("no line marker with the tooltip `{tooltip}`"));
            expect_hook(fixture.hooks().invoke_line_marker_navigation_handler(
                fixture.db(),
                fixture.file_id(),
                index,
            ));
            let after_state = workspace_feature_state(fixture, feature_name);
            assert_eq!(!before_state, after_state);
        });
    }

    /// `CargoExecutableRunLineMarkerContributorTest.doTest(filePath, text)`: `text` saved as is
    /// to `file_path` in the project directory, then `doTestFromFile`.
    #[track_caller]
    pub fn do_test_from_file(&self, file_path: &str, text: &str) {
        self.base.run(|fixture| {
            fixture.write_file(file_path, text);
            fixture.configure_from_temp_project_file(file_path);
            Self::check(fixture);
        });
    }
}

/// The single workspace package of the single Cargo project.
#[track_caller]
pub(super) fn single_workspace_package(fixture: &TestFixture) -> Package {
    let cargo_project = single_project(fixture.cargo_projects().service().as_ref());
    let workspace = workspace_or_fail(&cargo_project);
    let mut packages = workspace
        .packages()
        .filter(|it| it.origin() == PackageOrigin::Workspace);
    match (packages.next(), packages.next()) {
        (Some(pkg), None) => pkg,
        _ => panic!("Expected a single workspace package"),
    }
}

/// The state of `feature_name` in the workspace package of the single Cargo project.
#[track_caller]
fn workspace_feature_state(fixture: &TestFixture, feature_name: &str) -> FeatureState {
    single_workspace_package(fixture)
        .feature_state()
        .get(feature_name)
        .copied()
        .unwrap_or_else(|| panic!("Key {feature_name} is missing in the map."))
}

test_base!(
    /// `CargoTomlLineMarkerProviderTestBase`: `LineMarkerTestHelper` on `Cargo.toml`, whose lines
    /// end with `# - tooltip1,tooltip2` for the expected gutter markers.
    CargoTomlLineMarkerProviderTestBase {}
);

impl Default for CargoTomlLineMarkerProviderTestBase {
    fn default() -> Self {
        CargoTomlLineMarkerProviderTestBase::new()
    }
}

impl CargoTomlLineMarkerProviderTestBase {
    pub fn new() -> CargoTomlLineMarkerProviderTestBase {
        CargoTomlLineMarkerProviderTestBase {
            base: RsTestBase::new(),
        }
    }

    /// `doTestByText(source)`.
    #[track_caller]
    pub fn do_test_by_text(&self, source: &str) {
        self.base.run(|fixture| {
            fixture.configure_by_text_named("Cargo.toml", source);
            RsLineMarkerProviderTestBase::check(fixture);
        });
    }

    /// `CargoCrateDocLineMarkerProviderTest.doTest(source, expectedUrls)`: `doTestByText`, then
    /// the URLs the browser is asked to open when the navigation handlers of the markers are
    /// invoked one after another.
    #[track_caller]
    pub fn do_crate_doc_test(&self, source: &str, expected_urls: &[&str]) {
        self.base.run(|fixture| {
            fixture.configure_by_text_named("Cargo.toml", source);
            RsLineMarkerProviderTestBase::check(fixture);
            let urls = expect_hook(
                fixture
                    .hooks()
                    .line_marker_browser_urls(fixture.db(), fixture.file_id()),
            );
            let mut last_url: Option<String> = None;
            let mut actual = Vec::new();
            for url in urls {
                if url.is_some() {
                    last_url = url;
                }
                let url = last_url
                    .clone()
                    .expect("the navigation handler of a line marker opened no URL");
                actual.push(url);
            }
            assert_eq!(expected_urls, actual);
        });
    }

    /// `CargoCrateDocLineMarkerProviderTest.doCustomUrlTest(source, docBaseUrl, expectedUrls)`:
    /// `doTest` with `doc_base_url` as the external documentation base URL.
    #[track_caller]
    pub fn do_crate_doc_custom_url_test(
        &self,
        source: &str,
        doc_base_url: &str,
        expected_urls: &[&str],
    ) {
        with_external_documentation_base_url(doc_base_url, || {
            self.do_crate_doc_test(source, expected_urls);
        });
    }
}
