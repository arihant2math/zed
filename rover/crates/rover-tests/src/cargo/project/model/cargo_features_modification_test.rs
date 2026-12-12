//! Ported from intellij-rust: src/test/kotlin/org/rust/cargo/project/model/impl/CargoFeaturesModificationTest.kt

use std::collections::HashMap;
use std::sync::Arc;

use rover_cargo::project::model::{CargoProject, CargoProjectsService};
use rover_cargo::project::workspace::{
    FeatureName, FeatureState, Package, PackageFeature, PackageOrigin,
};
use rover_test_harness::file_tree::{Entry, file_tree_from_text_with_prefix};
use rover_test_harness::fixture::TestFixture;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::util::{single_project, trim_indent, workspace_or_fail};
use rustc_hash::FxHashSet;

const CLASS: &str = "CargoFeaturesModificationTest";

type TestFn = fn(&MethodContext<'_>);

pub fn register(runner: &mut CorpusRunner) {
    let tests: &[(&str, TestFn)] = &[
        ("test independent features", test_independent_features),
        ("test 2 dependent features", test_2_dependent_features),
        ("test 3 dependent features", test_3_dependent_features),
        (
            "test external dependency 2 dependent features",
            test_external_dependency_2_dependent_features,
        ),
        (
            "test external dependency 3 dependent features",
            test_external_dependency_3_dependent_features,
        ),
    ];
    for &(name, test) in tests {
        runner.register_ported(CLASS, name, test);
    }
}

struct CheckingStep {
    feature: &'static str,
    action: FeatureState,
    result: &'static str,
}

fn enable(feature: &'static str, result: &'static str) -> CheckingStep {
    CheckingStep {
        feature,
        action: FeatureState::Enabled,
        result,
    }
}

fn disable(feature: &'static str, result: &'static str) -> CheckingStep {
    CheckingStep {
        feature,
        action: FeatureState::Disabled,
        result,
    }
}

type BaseFeatures = Vec<(String, String)>;

struct ProjectPackageFeatureState {
    cargo_project: Arc<CargoProject>,
    pkg: Package,
    feature_state: HashMap<String, HashMap<FeatureName, FeatureState>>,
}

impl ProjectPackageFeatureState {
    fn capture(service: &dyn CargoProjectsService) -> ProjectPackageFeatureState {
        let cargo_project = single_project(service);
        let workspace = workspace_or_fail(&cargo_project);
        let mut workspace_packages = workspace
            .packages()
            .filter(|it| it.origin() == PackageOrigin::Workspace);
        let pkg = match (workspace_packages.next(), workspace_packages.next()) {
            (Some(pkg), None) => pkg,
            _ => panic!("Expected a single workspace package"),
        };
        let feature_state = workspace
            .packages()
            .filter(|it| {
                matches!(
                    it.origin(),
                    PackageOrigin::Workspace | PackageOrigin::Dependency
                )
            })
            .map(|it| {
                let state = it
                    .feature_state()
                    .iter()
                    .map(|(name, state)| (name.clone(), *state))
                    .collect();
                (it.name().to_owned(), state)
            })
            .collect();
        ProjectPackageFeatureState {
            cargo_project,
            pkg,
            feature_state,
        }
    }
}

fn remove_after<'a>(text: &'a str, s: &str) -> &'a str {
    text.find(s).map_or(text, |index| &text[..index])
}

fn base_features(toml: &str) -> BaseFeatures {
    toml.lines()
        .map(|it| {
            let line = remove_after(it, "#");
            let feature = remove_after(it, "=").trim();
            (feature.to_owned(), line.to_owned())
        })
        .collect()
}

fn with_state(
    features: &BaseFeatures,
    feature_state: &HashMap<FeatureName, FeatureState>,
) -> String {
    features
        .iter()
        .map(|(feature, line)| {
            let state = feature_state
                .get(feature)
                .unwrap_or_else(|| panic!("Feature `{feature}` not found"));
            let sign = if state.is_enabled() { "x" } else { " " };
            format!("{line}# [{sign}]")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Kotlin's `String.prependIndent`.
fn prepend_indent(text: &str, indent: &str) -> String {
    text.split('\n')
        .map(|line| {
            if line.trim().is_empty() {
                if line.len() < indent.len() {
                    indent.to_owned()
                } else {
                    line.to_owned()
                }
            } else {
                format!("{indent}{line}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn with_tree_state(
    features: &[(String, BaseFeatures)],
    feature_state: &HashMap<String, HashMap<FeatureName, FeatureState>>,
) -> String {
    let empty = HashMap::new();
    features
        .iter()
        .map(|(name, value)| {
            let state = feature_state.get(name).unwrap_or(&empty);
            format!(
                "#- {name}\n{}",
                prepend_indent(&with_state(value, state), "    ")
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn modify(
    service: &dyn CargoProjectsService,
    pfs: &ProjectPackageFeatureState,
    step: &CheckingStep,
) {
    let mut features = FxHashSet::default();
    features.insert(PackageFeature::new(pfs.pkg.clone(), step.feature));
    service.modify_features(&pfs.cargo_project, &features, step.action);
}

fn step_message(index: usize, step: &CheckingStep) -> String {
    let action = match step.action {
        FeatureState::Enabled => "enabled",
        FeatureState::Disabled => "disabled",
    };
    format!(
        "{}th iteration, just {action} `{}` ",
        index + 1,
        step.feature
    )
}

fn service(fixture: &TestFixture) -> &dyn CargoProjectsService {
    &**fixture.cargo_projects().service()
}

fn do_test(ctx: &MethodContext<'_>, toml: &str, steps: &[CheckingStep]) {
    ctx.run(|fixture| {
        let service = service(fixture);
        let toml_trimmed = trim_indent(toml);
        let base = base_features(&toml_trimmed);

        let mut pfs = ProjectPackageFeatureState::capture(service);
        let pkg_state = |pfs: &ProjectPackageFeatureState| {
            pfs.feature_state
                .get(pfs.pkg.name())
                .cloned()
                .unwrap_or_default()
        };
        assert_eq!(toml_trimmed, with_state(&base, &pkg_state(&pfs)));

        for (index, step) in steps.iter().enumerate() {
            modify(service, &pfs, step);
            pfs = ProjectPackageFeatureState::capture(service);
            assert_eq!(
                trim_indent(step.result),
                with_state(&base, &pkg_state(&pfs)),
                "{}",
                step_message(index, step)
            );
        }
    });
}

fn do_test_by_tree(ctx: &MethodContext<'_>, tree_toml: &str, steps: &[CheckingStep]) {
    ctx.run(|fixture| {
        let service = service(fixture);
        let toml_trimmed = trim_indent(tree_toml);
        let tree = file_tree_from_text_with_prefix(&toml_trimmed, "#");
        let base: Vec<(String, BaseFeatures)> = tree
            .root
            .children
            .iter()
            .map(|(name, entry)| {
                let Entry::File(Some(text)) = entry else {
                    panic!("`{name}` is not a file with text");
                };
                (name.clone(), base_features(&trim_indent(text)))
            })
            .collect();

        let mut pfs = ProjectPackageFeatureState::capture(service);
        assert_eq!(toml_trimmed, with_tree_state(&base, &pfs.feature_state));

        for (index, step) in steps.iter().enumerate() {
            modify(service, &pfs, step);
            pfs = ProjectPackageFeatureState::capture(service);
            assert_eq!(
                trim_indent(step.result),
                with_tree_state(&base, &pfs.feature_state),
                "{}",
                step_message(index, step)
            );
        }
    });
}

fn test_independent_features(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        foo = [] # [x]
        bar = [] # [x]
    "#,
        &[
            disable(
                "foo",
                r#"
        foo = [] # [ ]
        bar = [] # [x]
    "#,
            ),
            disable(
                "bar",
                r#"
        foo = [] # [ ]
        bar = [] # [ ]
    "#,
            ),
            enable(
                "foo",
                r#"
        foo = [] # [x]
        bar = [] # [ ]
    "#,
            ),
            enable(
                "bar",
                r#"
        foo = [] # [x]
        bar = [] # [x]
    "#,
            ),
        ],
    );
}

fn test_2_dependent_features(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        foo = ["dep"] # [x]
        dep = []      # [x]
    "#,
        &[
            disable(
                "dep",
                r#"
        foo = ["dep"] # [ ]
        dep = []      # [ ]
    "#,
            ),
            enable(
                "foo",
                r#"
        foo = ["dep"] # [x]
        dep = []      # [x]
    "#,
            ),
            disable(
                "foo",
                r#"
        foo = ["dep"] # [ ]
        dep = []      # [x]
    "#,
            ),
            disable(
                "dep",
                r#"
        foo = ["dep"] # [ ]
        dep = []      # [ ]
    "#,
            ),
            enable(
                "dep",
                r#"
        foo = ["dep"] # [ ]
        dep = []      # [x]
    "#,
            ),
        ],
    );
}

fn test_3_dependent_features(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        foo = ["dep"] # [x]
        bar = ["dep"] # [x]
        dep = []      # [x]
    "#,
        &[
            disable(
                "dep",
                r#"
        foo = ["dep"] # [ ]
        bar = ["dep"] # [ ]
        dep = []      # [ ]
    "#,
            ),
            enable(
                "foo",
                r#"
        foo = ["dep"] # [x]
        bar = ["dep"] # [ ]
        dep = []      # [x]
    "#,
            ),
            enable(
                "bar",
                r#"
        foo = ["dep"] # [x]
        bar = ["dep"] # [x]
        dep = []      # [x]
    "#,
            ),
            disable(
                "foo",
                r#"
        foo = ["dep"] # [ ]
        bar = ["dep"] # [x]
        dep = []      # [x]
    "#,
            ),
            disable(
                "bar",
                r#"
        foo = ["dep"] # [ ]
        bar = ["dep"] # [ ]
        dep = []      # [x]
    "#,
            ),
            disable(
                "dep",
                r#"
        foo = ["dep"] # [ ]
        bar = ["dep"] # [ ]
        dep = []      # [ ]
    "#,
            ),
            enable(
                "dep",
                r#"
        foo = ["dep"] # [ ]
        bar = ["dep"] # [ ]
        dep = []      # [x]
    "#,
            ),
        ],
    );
}

fn test_external_dependency_2_dependent_features(ctx: &MethodContext<'_>) {
    do_test_by_tree(
        ctx,
        r#"
    #- test-package
        foo = ["dep-lib-2/dep"] # [x]
    #- dep-lib-2
        dep = []                # [x]
    "#,
        &[
            disable(
                "foo",
                r#"
    #- test-package
        foo = ["dep-lib-2/dep"] # [ ]
    #- dep-lib-2
        dep = []                # [ ]
    "#,
            ),
            enable(
                "foo",
                r#"
    #- test-package
        foo = ["dep-lib-2/dep"] # [x]
    #- dep-lib-2
        dep = []                # [x]
    "#,
            ),
        ],
    );
}

fn test_external_dependency_3_dependent_features(ctx: &MethodContext<'_>) {
    do_test_by_tree(
        ctx,
        r#"
    #- test-package
        foo = ["dep-lib-2/dep"] # [x]
        bar = ["dep-lib-2/dep"] # [x]
    #- dep-lib-2
        dep = []                # [x]
    "#,
        &[
            disable(
                "foo",
                r#"
    #- test-package
        foo = ["dep-lib-2/dep"] # [ ]
        bar = ["dep-lib-2/dep"] # [x]
    #- dep-lib-2
        dep = []                # [x]
    "#,
            ),
            disable(
                "bar",
                r#"
    #- test-package
        foo = ["dep-lib-2/dep"] # [ ]
        bar = ["dep-lib-2/dep"] # [ ]
    #- dep-lib-2
        dep = []                # [ ]
    "#,
            ),
            enable(
                "foo",
                r#"
    #- test-package
        foo = ["dep-lib-2/dep"] # [x]
        bar = ["dep-lib-2/dep"] # [ ]
    #- dep-lib-2
        dep = []                # [x]
    "#,
            ),
            enable(
                "bar",
                r#"
    #- test-package
        foo = ["dep-lib-2/dep"] # [x]
        bar = ["dep-lib-2/dep"] # [x]
    #- dep-lib-2
        dep = []                # [x]
    "#,
            ),
        ],
    );
}
