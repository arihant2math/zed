//! Ported from intellij-rust: src/test/kotlin/org/rust/toml/inspections/MissingFeaturesInspectionTest.kt

use rover_cargo::project::workspace::{FeatureState, PackageFeature};
use rover_test_harness::harness::HighlightFlags;
use rover_test_harness::hooks::HighlightRequest;
use rover_test_harness::json_runner::{Arg, CorpusRunner, MethodContext, Unsupported};
use rover_test_harness::kotlin_dsl::file_tree_from_kotlin;
use rover_test_harness::toolchain::RsWithToolchainTestBase;
use rover_test_harness::util::{single_project, workspace_or_fail};
use rustc_hash::FxHashSet;
use smol_str::SmolStr;

const CLASS: &str = "MissingFeaturesInspectionTest";

pub fn register(runner: &mut CorpusRunner) {
    for method in [
        "test missing dependency feature",
        "test missing required target feature",
        "test missing dependency feature in manifest",
    ] {
        runner.register_method(CLASS, method, do_test);
    }
}

/// `doTest(pkgWithFeature, featureName, fileToCheck) { ... }`: with the feature disabled, the
/// whole `fileToCheck` is reported as missing it.
fn do_test(ctx: &MethodContext<'_>) -> Result<(), Unsupported> {
    let [call] = ctx.method.calls.as_slice() else {
        return Err(Unsupported::new("expected a single `doTest` call"));
    };
    let named = |name: &str| {
        call.named(name)
            .and_then(Arg::as_str)
            .map(str::to_owned)
            .ok_or_else(|| Unsupported::new(format!("no `{name}` argument")))
    };
    let pkg_with_feature = named("pkgWithFeature")?;
    let feature_name = named("featureName")?;
    let file_to_check = named("fileToCheck")?;
    let tree = file_tree_from_kotlin(
        call.positional()
            .last()
            .and_then(|it| it.as_code())
            .ok_or_else(|| Unsupported::new("no tree builder"))?,
    )?;
    let request = HighlightRequest {
        inspections: vec![SmolStr::new("MissingFeaturesInspection")],
        ..HighlightRequest::default()
    };
    RsWithToolchainTestBase::new(ctx.base()).run(|f| {
        f.create(&tree);
        let cargo_project = single_project(f.cargo_projects());
        let pkg = workspace_or_fail(&cargo_project)
            .packages()
            .find(|it| it.name() == pkg_with_feature)
            .unwrap_or_else(|| panic!("Package {pkg_with_feature} not found"));
        let features = FxHashSet::from_iter([PackageFeature::new(pkg, feature_name.as_str())]);
        f.cargo_projects()
            .modify_features(&cargo_project, &features, FeatureState::Disabled);
        let text = f.load_text(&file_to_check);
        f.save_text(
            &file_to_check,
            &format!(
                "<warning descr=\"Missing features: {pkg_with_feature}/{feature_name}\">{text}</warning>"
            ),
        );
        f.check_highlighting(&file_to_check, &request, HighlightFlags::default());
    });
    Ok(())
}
