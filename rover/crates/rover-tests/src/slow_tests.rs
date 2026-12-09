//! The `org.rustSlowTests` tests, ported by hand: their bodies run real Cargo and the toolchain
//! and check the result through the harness, beyond what the literal calls of the corpus say.

mod cargo_generated_items_resolve_test;
mod cargo_project_resolve_test;
mod cargo_project_service_test;
mod custom_target_cfg_resolve_test;
mod rs_compiler_sources_lazy_block_stub_creation_test;
mod rs_compiler_sources_perf_test;
mod rs_external_linter_pass_test;
mod rs_proc_macro_expansion_resolve_integration_test;
mod rs_typing_empty_file_fuzzy_test;
mod rs_unused_import_with_toolchain_inspection_test;
mod rustup_override_test;

use rover_base::openapiext::Testmark;
use rover_base::vfs::VfsPath;
use rover_test_harness::fixture::RsTestBase;
use rover_test_harness::hooks::HookError;
use rover_test_harness::json_runner::CorpusRunner;
use rover_test_harness::toolchain::{ToolchainFixture, toolchain};

/// The Kotlin files of the ported tests.
const KOTLIN_FILES: &[&str] = &[
    "src/test/kotlin/org/rustSlowTests/CargoProjectServiceTest.kt",
    "src/test/kotlin/org/rustSlowTests/RsCompilerSourcesLazyBlockStubCreationTest.kt",
    "src/test/kotlin/org/rustSlowTests/RsCompilerSourcesPerfTest.kt",
    "src/test/kotlin/org/rustSlowTests/RsExternalLinterPassTest.kt",
    "src/test/kotlin/org/rustSlowTests/RsTypingEmptyFileFuzzyTest.kt",
    "src/test/kotlin/org/rustSlowTests/RsUnusedImportWithToolchainInspectionTest.kt",
    "src/test/kotlin/org/rustSlowTests/cargo/RustupOverrideTest.kt",
    "src/test/kotlin/org/rustSlowTests/lang/resolve/CargoGeneratedItemsResolveTest.kt",
    "src/test/kotlin/org/rustSlowTests/lang/resolve/CargoProjectResolveTest.kt",
    "src/test/kotlin/org/rustSlowTests/lang/resolve/CustomTargetCfgResolveTest.kt",
    "src/test/kotlin/org/rustSlowTests/lang/resolve/RsProcMacroExpansionResolveIntegrationTest.kt",
];

/// A test method ported by hand: its body runs with the configuration from the annotations
/// and fails by panicking.
#[derive(Clone, Copy)]
struct PortedTest {
    class: &'static str,
    method: &'static str,
    run: fn(&RsTestBase),
}

/// Registers the hand-ported slow tests.
pub fn register(runner: &mut CorpusRunner) {
    for kotlin in KOTLIN_FILES {
        runner.support_deferred(kotlin);
    }
    runner.register_skip_reason(
        rs_proc_macro_expansion_resolve_integration_test::CLASS,
        rs_proc_macro_expansion_resolve_integration_test::skip_test_reason,
    );
    let tests = [
        cargo_project_service_test::TESTS,
        rs_compiler_sources_lazy_block_stub_creation_test::TESTS,
        rs_compiler_sources_perf_test::TESTS,
        rs_typing_empty_file_fuzzy_test::TESTS,
        rustup_override_test::TESTS,
        cargo_generated_items_resolve_test::TESTS,
        cargo_project_resolve_test::TESTS,
        custom_target_cfg_resolve_test::TESTS,
        rs_proc_macro_expansion_resolve_integration_test::TESTS,
        rs_external_linter_pass_test::TESTS,
        rs_unused_import_with_toolchain_inspection_test::TESTS,
    ];
    for &test in tests.concat().iter() {
        runner.register_method(test.class, test.method, move |ctx| {
            (test.run)(&ctx.base());
            Ok(())
        });
    }
}

/// A test method of a class extending `RsWithToolchainTestBase`.
const fn toolchain_test(
    class: &'static str,
    method: &'static str,
    run: fn(&RsTestBase),
) -> PortedTest {
    PortedTest { class, method, run }
}

/// The system-independent path of a local directory, `VirtualFile.path`.
fn local_path(path: &VfsPath) -> String {
    path.as_local()
        .unwrap_or_else(|| panic!("`{path}` is not a local path"))
        .as_str()
        .replace('\\', "/")
}

/// The path of a local directory as the toolchain sees it, `toolchain.toRemotePath`.
fn remote_path(path: &VfsPath) -> String {
    let local = local_path(path);
    match toolchain() {
        Some(toolchain) => toolchain.to_remote_path(&local),
        None => local,
    }
}

/// The testmark of a Kotlin testmark object like `CrateGraphTestmarks.CyclicDevDependency`.
#[track_caller]
fn testmark(f: &ToolchainFixture, name: &str) -> &'static Testmark {
    f.fixture().hooks().testmark(name).unwrap_or_else(|| {
        std::panic::panic_any(HookError::Unsupported(format!(
            "testmark `{name}` is not registered"
        )))
    })
}
