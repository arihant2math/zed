//! Ported from intellij-rust: src/test/kotlin/org/rustPerformanceTests/RsBuildDefMapTest.kt

use rover_core::resolve2::get_all_def_maps;
use rover_test_harness::fixture::RsTestBase;
use rover_test_harness::hooks::{MacroExpansionScope, expect_hook};
use rover_test_harness::json_runner::CorpusRunner;
use rover_test_harness::real_project::{RealProjectInfo, RsRealProjectTestBase, open_real_project};

use super::ProjectTest;

const CLASS: &str = "RsBuildDefMapTest";

const TESTS: &[ProjectTest] = &[
    ("test build rustc", RealProjectInfo::rustc),
    ("test build Cargo", RealProjectInfo::cargo),
    ("test build mysql_async", RealProjectInfo::mysql_async),
    ("test build tokio", RealProjectInfo::tokio),
    ("test build bevy", RealProjectInfo::bevy),
    ("test build clap", RealProjectInfo::clap),
    ("test build diesel", RealProjectInfo::diesel),
    ("test build rust_analyzer", RealProjectInfo::rust_analyzer),
    ("test build xi_editor", RealProjectInfo::xi_editor),
    ("test build juniper", RealProjectInfo::juniper),
];

pub fn register(runner: &mut CorpusRunner) {
    runner.register_skip_reason(CLASS, |base| {
        let method = base.name()?;
        let (_, info) = TESTS.iter().find(|(name, _)| *name == method)?;
        info().skip_reason()
    });
    super::register_project_tests(runner, CLASS, TESTS, do_test);
}

fn do_test(base: &RsTestBase, info: RealProjectInfo) {
    let base = RsRealProjectTestBase::new(base.clone());
    let name = base.name().to_owned();
    base.run(|f| {
        expect_hook(
            f.hooks()
                .set_macro_expansion_scope(f.db(), MacroExpansionScope::All, &name),
        );
        open_real_project(f, &info);

        let def_maps = get_all_def_maps(f.db());
        assert!(!def_maps.is_empty(), "Check failed.");
    });
}
