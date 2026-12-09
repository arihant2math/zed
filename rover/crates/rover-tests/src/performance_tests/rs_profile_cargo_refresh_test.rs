//! Ported from intellij-rust: src/test/kotlin/org/rustPerformanceTests/RsProfileCargoRefreshTest.kt

use rover_core::resolve2::get_all_def_maps;
use rover_test_harness::fixture::RsTestBase;
use rover_test_harness::json_runner::CorpusRunner;
use rover_test_harness::real_project::{
    RealProjectInfo, RsRealProjectTestBase, open_perf_project, profile,
};

pub fn register(runner: &mut CorpusRunner) {
    super::register_project_tests(
        runner,
        "RsProfileCargoRefreshTest",
        &[("test Cargo", RealProjectInfo::cargo)],
        do_profile,
    );
}

fn do_profile(base: &RsTestBase, info: RealProjectInfo) {
    RsRealProjectTestBase::new(base.clone()).run(|f| {
        open_perf_project(f, &info);
        profile("Cargo refresh", 10, || {
            f.refresh_all_projects();
            get_all_def_maps(f.db());
        });
    });
}
