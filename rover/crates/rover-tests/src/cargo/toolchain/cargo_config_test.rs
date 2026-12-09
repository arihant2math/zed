//! Ported from intellij-rust: src/test/kotlin/org/rust/cargo/toolchain/CargoConfigTest.kt

use rover_cargo::cargo::cargo_config::{CargoConfig, EnvValue};
use rover_test_harness::file_tree::FileTreeBuilder;
use rover_test_harness::json_runner::CorpusRunner;
use rover_test_harness::toolchain::ToolchainFixture;
use rover_test_harness::util::single_workspace;

use crate::cargo::project::CUSTOM_TARGET_JSON;
use crate::runconfig::register_toolchain_tests;

const CARGO_TOML: &str = r#"
    [package]
    name = "foo"
    version = "0.1.0"
"#;

pub fn register(runner: &mut CorpusRunner) {
    register_toolchain_tests(
        runner,
        "CargoConfigTest",
        &[
            ("test default config", test_default_config),
            ("test build target", test_build_target),
            ("test multiple build targets", test_multiple_build_targets),
            ("test custom build target", test_custom_build_target),
            (
                "test multiple custom build targets",
                test_multiple_custom_build_targets,
            ),
            ("test env", test_env),
        ],
    );
}

fn cargo_package(b: &mut FileTreeBuilder) {
    b.file("Cargo.toml", Some(CARGO_TOML));
    b.dir("src", |b| {
        b.file("main.rs", None);
    });
}

fn cargo_config_toml(b: &mut FileTreeBuilder, name: &str, text: &str) {
    b.dir(".cargo", |b| {
        b.toml(name, text);
    });
}

fn build_targets(f: &ToolchainFixture) -> Vec<String> {
    single_workspace(f.cargo_projects())
        .cargo_config()
        .build_targets
        .clone()
}

/// `testProject.root.findChild(name)!!.path`.
fn root_child_path(f: &ToolchainFixture, name: &str) -> String {
    let path = f.local_path(name);
    assert!(path.exists(), "no `{name}` in the project root");
    path.as_str().replace('\\', "/")
}

fn test_default_config(f: &mut ToolchainFixture) {
    f.build_project(cargo_package);
    let cargo_config = single_workspace(f.cargo_projects()).cargo_config().clone();
    assert_eq!(CargoConfig::default(), cargo_config);
}

fn test_build_target(f: &mut ToolchainFixture) {
    f.build_project(|b| {
        cargo_config_toml(
            b,
            "config.toml",
            r#"
            [build]
            target = "wasm32-unknown-unknown"
        "#,
        );
        cargo_package(b);
    });
    assert_eq!(vec!["wasm32-unknown-unknown".to_owned()], build_targets(f));
}

fn test_multiple_build_targets(f: &mut ToolchainFixture) {
    f.build_project(|b| {
        cargo_config_toml(
            b,
            "config.toml",
            r#"
            [build]
            target = ["wasm32-unknown-unknown", "aarch64-apple-darwin"]
        "#,
        );
        cargo_package(b);
    });
    assert_eq!(
        vec![
            "wasm32-unknown-unknown".to_owned(),
            "aarch64-apple-darwin".to_owned()
        ],
        build_targets(f)
    );
}

fn test_custom_build_target(f: &mut ToolchainFixture) {
    f.build_project(|b| {
        cargo_config_toml(
            b,
            "config",
            r#"
            [build]
            target = "custom-target.json"
        "#,
        );
        b.file("custom-target.json", Some(CUSTOM_TARGET_JSON));
        cargo_package(b);
    });
    let build_targets = build_targets(f);
    assert_eq!(1, build_targets.len());
    assert_eq!(root_child_path(f, "custom-target.json"), build_targets[0]);
}

const CUSTOM_WASM32_JSON: &str = r#"
    {
      "arch": "wasm32",
      "crt-objects-fallback": "true",
      "data-layout": "e-m:e-p:32:32-p10:8:8-p20:8:8-i64:64-n32:64-S128-ni:1:10:20",
      "default-adjusted-cabi": "wasm",
      "default-hidden-visibility": true,
      "dll-prefix": "",
      "dll-suffix": ".wasm",
      "dynamic-linking": true,
      "eh-frame-header": false,
      "emit-debug-gdb-scripts": false,
      "exe-suffix": ".wasm",
      "generate-arange-section": false,
      "has-thread-local": true,
      "is-like-wasm": true,
      "limit-rdylib-exports": false,
      "linker": "rust-lld",
      "linker-flavor": "wasm-ld",
      "linker-is-gnu": false,
      "lld-flavor": "wasm",
      "llvm-target": "wasm32-unknown-unknown",
      "max-atomic-width": 64,
      "only-cdylib": true,
      "os": "unknown",
      "panic-strategy": "abort",
      "relocation-model": "static",
      "singlethread": true,
      "target-family": [
        "wasm"
      ],
      "target-pointer-width": "32",
      "tls-model": "local-exec"
    }
"#;

fn test_multiple_custom_build_targets(f: &mut ToolchainFixture) {
    f.build_project(|b| {
        cargo_config_toml(
            b,
            "config",
            r#"
            [build]
            target = ["custom-aarch64.json", "custom-wasm32.json"]
        "#,
        );
        b.file("custom-aarch64.json", Some(CUSTOM_TARGET_JSON));
        b.file("custom-wasm32.json", Some(CUSTOM_WASM32_JSON));
        cargo_package(b);
    });
    let build_targets = build_targets(f);
    assert_eq!(2, build_targets.len());
    assert_eq!(root_child_path(f, "custom-aarch64.json"), build_targets[0]);
    assert_eq!(root_child_path(f, "custom-wasm32.json"), build_targets[1]);
}

fn test_env(f: &mut ToolchainFixture) {
    f.build_project(|b| {
        cargo_config_toml(
            b,
            "config.toml",
            r#"
            [env]
            foo = "42"
            bar = { value = "24", force = true }
            baz = { value = "hello/world", relative = true }
            qwe = { value = "value", unknown_field = 123 }
        "#,
        );
        cargo_package(b);
    });
    let workspace = single_workspace(f.cargo_projects());
    let env = &workspace.cargo_config().env;
    assert_eq!(Some(&EnvValue::new("42")), env.get("foo"));
    assert_eq!(
        Some(&EnvValue {
            is_forced: true,
            ..EnvValue::new("24")
        }),
        env.get("bar")
    );
    assert_eq!(
        Some(&EnvValue {
            is_relative: true,
            ..EnvValue::new("hello/world")
        }),
        env.get("baz")
    );
    assert_eq!(Some(&EnvValue::new("value")), env.get("qwe"));
}
