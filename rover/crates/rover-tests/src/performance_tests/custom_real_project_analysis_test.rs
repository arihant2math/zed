//! Ported from intellij-rust: src/test/kotlin/org/rustPerformanceTests/CustomRealProjectAnalysisTest.kt

use std::path::Path;

use rover_test_harness::fixture::RsTestBase;
use rover_test_harness::json_runner::CorpusRunner;
use rover_test_harness::real_project::RealProjectInfo;
use serde::Deserialize;

use super::rs_real_project_analysis_test::{
    Annotation, AnnotationConsumer, RsRealProjectAnalysisTest,
};

pub fn register(runner: &mut CorpusRunner) {
    runner.register_skip_reason("CustomRealProjectAnalysisTest", |_| {
        std::env::var_os("PROJECTS").is_none().then(|| {
            "runs only in the regressions workflow, with the projects of the `PROJECTS` env \
             variable, which is not set"
                .to_owned()
        })
    });
    runner.register_method("CustomRealProjectAnalysisTest", "test", |ctx| {
        test(&ctx.base());
        Ok(())
    });
}

/// A project of the `PROJECTS` variable, `RealProjectInfo` as Jackson reads it.
#[derive(Debug, Deserialize)]
struct ProjectJson {
    name: String,
    path: Option<String>,
    #[serde(default)]
    repository: String,
    #[serde(default)]
    exclude: Vec<String>,
}

/// The parameters: the projects of the `PROJECTS` JSON list, analyzed with their dependencies
/// if `ANALYZE_DEPENDENCIES` is `true`.
fn data() -> Vec<(RealProjectInfo, bool)> {
    let projects_str =
        std::env::var("PROJECTS").unwrap_or_else(|_| panic!("Can't find `PROJECTS` env variable"));
    let projects: Vec<ProjectJson> = serde_json::from_str(&projects_str)
        .unwrap_or_else(|error| panic!("Can't parse `PROJECTS`: {error}"));
    let analyze_dependencies = match std::env::var("ANALYZE_DEPENDENCIES").as_deref() {
        Ok("true") => true,
        Ok("false") => false,
        Ok(other) => panic!("The string doesn't represent a boolean value: {other}"),
        Err(_) => panic!("Can't find `ANALYZE_DEPENDENCIES` env variable"),
    };
    projects
        .into_iter()
        .map(|it| {
            let info = RealProjectInfo {
                path: it.path.unwrap_or_else(|| it.name.clone()),
                name: it.name,
                repository: it.repository,
                exclude: it.exclude,
            };
            (info, analyze_dependencies)
        })
        .collect()
}

fn test(base: &RsTestBase) {
    for (info, analyze_dependencies) in data() {
        let mut consumer = JsonConsumer {
            info: info.clone(),
            annotations: Vec::new(),
        };
        RsRealProjectAnalysisTest::new(base.clone(), analyze_dependencies)
            .do_test_with(&info, &mut consumer);
    }
}

/// Writes the annotations to `regressions/<name><RESULT_SUFFIX>.json`.
struct JsonConsumer {
    info: RealProjectInfo,
    annotations: Vec<Annotation>,
}

impl AnnotationConsumer for JsonConsumer {
    fn consume_annotation(&mut self, annotation: Annotation) {
        self.annotations.push(annotation);
    }

    // Should be synchronized with `scripts/calculate_regressions.py`
    fn finish(&mut self) {
        let test_dir = Path::new("regressions");
        std::fs::create_dir_all(test_dir)
            .unwrap_or_else(|error| panic!("cannot create {}: {error}", test_dir.display()));
        let result_suffix = std::env::var("RESULT_SUFFIX").unwrap_or_default();
        let mut annotations = self.annotations.clone();
        annotations.sort_by(|a, b| {
            (&a.file_path, a.line, a.column).cmp(&(&b.file_path, b.line, b.column))
        });
        let path = test_dir.join(format!("{}{result_suffix}.json", self.info.name));
        let json =
            serde_json::to_string_pretty(&annotations).expect("invariant: annotations serialize");
        std::fs::write(&path, json)
            .unwrap_or_else(|error| panic!("cannot write {}: {error}", path.display()));
    }
}
