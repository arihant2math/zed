//! Ported from intellij-rust: src/test/kotlin/org/rust/cargo/util/CargoCommandCompletionProviderTest.kt
//! Ported from intellij-rust: src/test/kotlin/org/rust/cargo/util/CargoWithToolchainCommandCompletionProviderTest.kt

use std::sync::Arc;

use camino::Utf8PathBuf;
use rover_cargo::cargo::{CargoConfig, CfgOptions};
use rover_cargo::project::model::CargoProjectsService;
use rover_cargo::project::model::impl_::default_edition_for_tests;
use rover_cargo::project::workspace::{
    CargoWorkspace, CargoWorkspaceData, CargoWorkspaceDataPackage, CargoWorkspaceDataTarget,
    LibKind, LibKinds, PackageOrigin, TargetKind,
};
use rover_ide::runconfig::completion::cargo_command_completion_provider::CargoCommandCompletionProvider;
use rover_ide::runconfig::completion::rs_command_completion_provider::RsCommandCompletionProvider;
use rover_test_harness::fixture::TestFixture;
use rover_test_harness::json_runner::{
    Arg, CorpusRunner, DriverContext, MethodContext, Unsupported,
};
use rover_test_harness::toolchain::ToolchainFixture;
use rover_test_harness::util::single_project;

use crate::runconfig::register_toolchain_tests;

const CLASS: &str = "CargoCommandCompletionProviderTest";

pub fn register(runner: &mut CorpusRunner) {
    runner.register(CLASS, "checkCompletion", check_completion_driver);
    runner.register_ported(
        CLASS,
        "test split context prefix",
        test_split_context_prefix,
    );
    runner.register_ported(
        CLASS,
        "test suggest manifest path",
        test_suggest_manifest_path,
    );
    register_toolchain_tests(
        runner,
        "CargoWithToolchainCommandCompletionProviderTest",
        &[(
            "test target triple completion includes popular targets",
            test_target_triple_completion_includes_popular_targets,
        )],
    );
}

fn cargo_projects(fixture: &TestFixture) -> Arc<dyn CargoProjectsService> {
    fixture.cargo_projects().service().clone()
}

/// `CargoCommandCompletionProviderTest.complete(text, cargoProjects, testWorkspace)`.
pub fn complete(
    text: &str,
    cargo_projects: Arc<dyn CargoProjectsService>,
    test_workspace: Option<CargoWorkspace>,
) -> Vec<String> {
    let provider = CargoCommandCompletionProvider::with_workspace(cargo_projects, test_workspace);
    let (ctx, prefix) = provider.split_context_prefix(text);
    let prefix = prefix.to_lowercase();
    provider
        .complete(&ctx)
        .iter()
        .filter(|it| {
            it.all_lookup_strings()
                .any(|it| it.to_lowercase().starts_with(&prefix))
        })
        .map(|it| it.lookup_string().to_owned())
        .collect()
}

fn test_workspace() -> CargoWorkspace {
    let target = |name: &str, kind: TargetKind| CargoWorkspaceDataTarget {
        crate_root_url: "/tmp/lib/rs".to_owned(),
        name: name.to_owned(),
        kind,
        edition: default_edition_for_tests(),
        doctest: true,
        required_features: Vec::new(),
    };
    let pkg = |name: &str, is_workspace_member: bool, targets: Vec<CargoWorkspaceDataTarget>| {
        CargoWorkspaceDataPackage {
            id: format!("{name} 1.0.0"),
            content_root_url: "/tmp".to_owned(),
            name: name.to_owned(),
            version: "1.0.0".to_owned(),
            targets,
            source: None,
            origin: if is_workspace_member {
                PackageOrigin::Workspace
            } else {
                PackageOrigin::Dependency
            },
            edition: default_edition_for_tests(),
            features: Default::default(),
            enabled_features: Default::default(),
            cfg_options: Some(CfgOptions::default()),
            env: Default::default(),
            out_dir_url: None,
            proc_macro_artifact: None,
        }
    };
    let lib = TargetKind::Lib(LibKinds::of(&[LibKind::Lib]));
    let packages = vec![
        pkg(
            "foo",
            true,
            vec![
                target("foo", lib.clone()),
                target("bar", TargetKind::Bin),
                target("baz", TargetKind::Bin),
            ],
        ),
        pkg("quux", false, vec![target("quux", lib)]),
    ];
    CargoWorkspace::deserialize(
        Utf8PathBuf::from("/my-crate/Cargo.toml"),
        &CargoWorkspaceData {
            packages,
            ..CargoWorkspaceData::default()
        },
        CfgOptions::default(),
        CargoConfig::default(),
    )
}

#[track_caller]
fn check_completion(fixture: &TestFixture, text: &str, expected: &[String]) {
    let actual = complete(text, cargo_projects(fixture), Some(test_workspace()));
    assert!(
        actual == expected,
        "\nExpected:\n{expected:?}\n\nActual:\n{actual:?}"
    );
}

/// `checkCompletion(text, listOf(...))`.
fn check_completion_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let text = ctx.call.string(0)?.to_owned();
    let expected: Vec<String> = match ctx.call.positional().get(1).copied() {
        Some(Arg::Call { callee, args }) if callee == "emptyList" && args.is_empty() => Vec::new(),
        Some(arg) => arg
            .as_strings()
            .ok_or_else(|| Unsupported::new("the expected completions are not literal"))?
            .into_iter()
            .map(str::to_owned)
            .collect(),
        None => return Err(Unsupported::new("no expected completions")),
    };
    ctx.base()
        .run(|fixture| check_completion(fixture, &text, &expected));
    Ok(())
}

fn test_split_context_prefix(ctx: &MethodContext<'_>) {
    ctx.run(|fixture| {
        let provider =
            CargoCommandCompletionProvider::with_workspace(cargo_projects(fixture), None);
        let do_check = |text: &str, ctx: &str, prefix: &str| {
            let (actual_ctx, actual_prefix) = provider.split_context_prefix(text);
            assert_eq!(ctx, actual_ctx);
            assert_eq!(prefix, actual_prefix);
        };
        do_check("build", "", "build");
        do_check("b", "", "b");
        do_check("build ", "build", "");
    });
}

fn test_suggest_manifest_path(ctx: &MethodContext<'_>) {
    ctx.run(|fixture| {
        let manifest = single_project(&*cargo_projects(fixture))
            .manifest()
            .to_string();
        check_completion(fixture, "run --manifest-path ", &[manifest]);
    });
}

fn test_target_triple_completion_includes_popular_targets(f: &mut ToolchainFixture) {
    f.build_project(|b| {
        b.toml(
            "Cargo.toml",
            r#"
            [package]
            name = "hello"
            version = "0.1.0"
            authors = []
        "#,
        );
        b.dir("src", |b| {
            b.rust(
                "main.rs",
                r#"
                fn main() {}
            "#,
            );
        });
    });
    let cargo_projects = cargo_projects(f.fixture());
    let cargo_project = cargo_projects
        .all_projects()
        .into_iter()
        .next()
        .expect("no Cargo projects");
    let completions = complete(
        "build --target ",
        cargo_projects,
        cargo_project.workspace().cloned(),
    );
    for target in [
        // Tier 1
        "aarch64-unknown-linux-gnu",
        "i686-pc-windows-gnu",
        "i686-pc-windows-msvc",
        "i686-pc-windows-msvc",
        "x86_64-apple-darwin",
        "x86_64-pc-windows-gnu",
        "x86_64-pc-windows-msvc",
        "x86_64-pc-windows-gnu",
        // Other popular
        "wasm32-unknown-unknown",
        "wasm32-wasi",
    ] {
        assert!(
            completions.iter().any(|it| it == target),
            "{completions:?} doesn't contain `{target}`"
        );
    }
}
