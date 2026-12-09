//! Ported from intellij-rust: src/test/kotlin/org/rustPerformanceTests/RsProfileBuildDefMapTest.kt

use rover_core::resolve2::force_rebuild_def_map_for_all_crates;
use rover_test_harness::fixture::RsTestBase;
use rover_test_harness::json_runner::CorpusRunner;
use rover_test_harness::real_project::{
    RealProjectInfo, RsRealProjectTestBase, open_perf_project, profile,
};

pub fn register(runner: &mut CorpusRunner) {
    super::register_project_tests(
        runner,
        "RsProfileBuildDefMapTest",
        &[
            ("test rustc", RealProjectInfo::rustc),
            ("test Cargo", RealProjectInfo::cargo),
            ("test mysql_async", RealProjectInfo::mysql_async),
            ("test tokio", RealProjectInfo::tokio),
            ("test bevy", RealProjectInfo::bevy),
            ("test clap", RealProjectInfo::clap),
            ("test diesel", RealProjectInfo::diesel),
            ("test rust_analyzer", RealProjectInfo::rust_analyzer),
            ("test xi_editor", RealProjectInfo::xi_editor),
            ("test juniper", RealProjectInfo::juniper),
        ],
        do_test,
    );
}

fn do_test(base: &RsTestBase, info: RealProjectInfo) {
    RsRealProjectTestBase::new(base.clone()).run(|f| {
        open_perf_project(f, &info);
        profile("buildDefMap", 10, || {
            force_rebuild_def_map_for_all_crates(f.db(), false);
        });
    });
}
