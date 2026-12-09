//! Ported from intellij-rust: src/test/kotlin/org/rustPerformanceTests/RsProfileResolveTest.kt

use rover_core::psi::rs_psi_manager::rust_psi_manager;
use rover_test_harness::json_runner::CorpusRunner;
use rover_test_harness::real_project::{
    RealProjectInfo, RsRealProjectTestBase, open_perf_project, profile,
};

use super::{ProjectFileTest, reference_elements, resolve_all};

const CLASS: &str = "RsProfileResolveTest";

pub fn register(runner: &mut CorpusRunner) {
    let tests: [ProjectFileTest; 4] = [
        (
            "test Cargo",
            RealProjectInfo::cargo,
            "src/cargo/core/resolver/mod.rs",
        ),
        (
            "test mysql_async",
            RealProjectInfo::mysql_async,
            "src/conn/mod.rs",
        ),
        (
            "test clap",
            RealProjectInfo::clap,
            "clap_derive/src/parse.rs",
        ),
        // very big file
        (
            "test core_arch",
            RealProjectInfo::stdarch,
            "crates/core_arch/src/x86/avx512f.rs",
        ),
    ];
    for (method, info, file_path) in tests {
        runner.register_method(CLASS, method, move |ctx| {
            profile_resolve(&RsRealProjectTestBase::new(ctx.base()), info(), file_path);
            Ok(())
        });
    }
}

fn profile_resolve(base: &RsRealProjectTestBase, info: RealProjectInfo, file_path: &str) {
    base.run(|f| {
        open_perf_project(f, &info);
        let file = f.configure_from_temp_project_file(file_path);

        let db = f.db().clone();
        let references = reference_elements(&db, file);
        profile("Resolved all file references", 10, || {
            rust_psi_manager(&db).inc_rust_structure_modification_count(&db);
            resolve_all(&db, &references);
        });
    });
}
