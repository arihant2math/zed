//! Ported from intellij-rust: src/test/kotlin/org/rustPerformanceTests/RsRealProjectAnalysisTest.kt

use std::fmt;

use rover_base::ids::FileId;
use rover_cargo::project::workspace::PackageOrigin;
use rover_core::crate_::{CrateGraphServiceExt, CrateRef};
use rover_core::psi::element::AnyRsMod;
use rover_core::psi::ext::RsModExt;
use rover_core::psi::rs_file::RsFile;
use rover_core::resolve2::DefMapServiceExt;
use rover_db::RoverDb;
use rover_db::index::SourceRootKind;
use rover_ide::framework::HighlightSeverity;
use rover_test_harness::fixture::RsTestBase;
use rover_test_harness::hooks::{
    HighlightRequest, InspectionOption, MacroExpansionScope, expect_hook,
};
use rover_test_harness::json_runner::CorpusRunner;
use rover_test_harness::real_project::{RealProjectInfo, RsRealProjectTestBase, open_real_project};
use serde::{Deserialize, Serialize};
use smol_str::SmolStr;

use super::logical_position;
use crate::engine::highlight::highlight_infos;

const STDLIB: &str = "stdlib";

/// Inspections with "WARNING" level should be added to this list to be checked.
const FORCIBLY_ENABLED_INSPECTIONS: &[&str] = &["RsUnusedImport"];

pub fn register(runner: &mut CorpusRunner) {
    super::register_project_tests(
        runner,
        "RsRealProjectAnalysisTest",
        &[
            // Don't run it on Rustc! It's a kind of stress-test
            ("test analyze rustc", RealProjectInfo::rustc),
            ("test analyze Cargo", RealProjectInfo::cargo),
            ("test analyze mysql_async", RealProjectInfo::mysql_async),
            ("test analyze tokio", RealProjectInfo::tokio),
            ("test analyze bevy", RealProjectInfo::bevy),
            ("test analyze clap", RealProjectInfo::clap),
            ("test analyze diesel", RealProjectInfo::diesel),
            ("test analyze rust_analyzer", RealProjectInfo::rust_analyzer),
            ("test analyze xi_editor", RealProjectInfo::xi_editor),
            ("test analyze juniper", RealProjectInfo::juniper),
        ],
        |base, info| {
            RsRealProjectAnalysisTest::new(base.clone(), true).do_test(&info, false);
        },
    );
}

/// Receives the error highlights of the analyzed files.
pub trait AnnotationConsumer {
    fn consume_annotation(&mut self, annotation: Annotation);

    fn finish(&mut self);
}

/// Fails on the first error highlight.
pub struct FailFast;

impl AnnotationConsumer for FailFast {
    fn consume_annotation(&mut self, annotation: Annotation) {
        panic!("{annotation}");
    }

    fn finish(&mut self) {}
}

/// Fails at the end with all error highlights.
#[derive(Default)]
pub struct CollectAllExceptions {
    annotations: Vec<String>,
}

impl AnnotationConsumer for CollectAllExceptions {
    fn consume_annotation(&mut self, annotation: Annotation) {
        self.annotations.push(annotation.to_string());
    }

    fn finish(&mut self) {
        if !self.annotations.is_empty() {
            panic!(
                "Error annotations found ({}):\n\n{}",
                self.annotations.len(),
                self.annotations.join("\n\n")
            );
        }
    }
}

/// An error highlight of a project file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Annotation {
    pub file_path: String,
    /// 1-based.
    pub line: usize,
    /// 1-based.
    pub column: usize,
    pub highlighted_text: String,
    pub error: Option<String>,
    pub inspection_tool_id: Option<String>,
}

impl fmt::Display for Annotation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}:{}:{} '{}' ({})",
            self.file_path,
            self.line,
            self.column,
            self.highlighted_text,
            self.error.as_deref().unwrap_or("null")
        )?;
        if let Some(inspection_tool_id) = &self.inspection_tool_id {
            write!(f, " by {inspection_tool_id}")?;
        }
        Ok(())
    }
}

/// `RsRealProjectAnalysisTest`: highlights all files of the crates of a real project with
/// all annotators and inspections, reporting the errors.
pub struct RsRealProjectAnalysisTest {
    base: RsRealProjectTestBase,
    analyze_dependencies: bool,
}

impl RsRealProjectAnalysisTest {
    pub fn new(base: RsTestBase, analyze_dependencies: bool) -> RsRealProjectAnalysisTest {
        RsRealProjectAnalysisTest {
            base: RsRealProjectTestBase::new(base),
            analyze_dependencies,
        }
    }

    pub fn do_test(&self, info: &RealProjectInfo, fail_on_first_file_with_errors: bool) {
        if fail_on_first_file_with_errors {
            self.do_test_with(info, &mut FailFast);
        } else {
            self.do_test_with(info, &mut CollectAllExceptions::default());
        }
    }

    pub fn do_test_with(&self, info: &RealProjectInfo, consumer: &mut dyn AnnotationConsumer) {
        let name = self.base.name().to_owned();
        self.base.run(|f| {
            expect_hook(f.hooks().set_macro_expansion_scope(
                f.db(),
                MacroExpansionScope::All,
                &name,
            ));
            let request = set_up_inspections();

            println!("Opening the project `{}`", info.name);
            let Some(base) = open_real_project(f, info) else {
                return;
            };

            println!("Collecting files to analyze");

            let db = f.db().clone();
            let crates = self.crates_to_analyze(&db, info);
            let files: Vec<FileId> = crates
                .iter()
                .flat_map(|it| files_to_analyze(&db, it))
                .collect();

            let crate_ids: Vec<_> = crates.iter().filter_map(|it| it.id()).collect();
            db.def_map_service()
                .get_or_update_if_needed_list(&db, &crate_ids);

            for (index, &file) in files.iter().enumerate() {
                let file_path = db
                    .file_path(file)
                    .expect("invariant: a crate file has a path");
                let path = file_path
                    .relative_to(&base)
                    .filter(|it| !it.is_empty())
                    .unwrap_or_else(|| file_path.to_string());
                println!("Analyzing {index}/{} {path}", files.len());
                f.open_file_id_in_editor(file);
                let text = f.file_text();
                let infos = expect_hook(highlight_infos(&db, file, &request));
                for mut highlight_info in infos {
                    if highlight_info
                        .inspection_tool_id
                        .is_some_and(|it| FORCIBLY_ENABLED_INSPECTIONS.contains(&it))
                    {
                        highlight_info.annotation.severity = HighlightSeverity::Error;
                    }
                    let annotation = highlight_info.annotation;
                    if annotation.severity < HighlightSeverity::Error {
                        continue;
                    }
                    let range = annotation.range;
                    let (line, column) = logical_position(&text, range.start());
                    consumer.consume_annotation(Annotation {
                        file_path: path.clone(),
                        // Use 1-based indexing to be compatible with editor UI and `Go to
                        // Line/Column` action
                        line: line + 1,
                        column: column + 1,
                        highlighted_text: text[range].to_owned(),
                        error: annotation.message,
                        inspection_tool_id: highlight_info.inspection_tool_id.map(str::to_owned),
                    });
                }
            }
            consumer.finish();
        });
    }

    fn crates_to_analyze(&self, db: &RoverDb, info: &RealProjectInfo) -> Vec<CrateRef> {
        let is_stdlib = info.name == STDLIB;
        let crates = db.crate_graph().top_sorted_crates(db);
        crates
            .iter()
            .rev()
            .filter(|it| {
                let origin = it.origin();
                if !is_stdlib
                    && matches!(
                        origin,
                        PackageOrigin::Stdlib | PackageOrigin::StdlibDependency
                    )
                {
                    return false;
                }
                if !self.analyze_dependencies && origin != PackageOrigin::Workspace {
                    return false;
                }
                it.root_mod_file()
                    .is_some_and(|crate_root| should_index_file(db, crate_root))
            })
            .cloned()
            .collect()
    }
}

/// `shouldIndexFile(project, file)` of the def maps.
fn should_index_file(db: &RoverDb, file: FileId) -> bool {
    db.source_root(file) != SourceRootKind::MacroExpansion
}

/// The files of the modules of `crate_`, from the crate root down.
fn files_to_analyze(db: &RoverDb, crate_: &CrateRef) -> Vec<FileId> {
    fn go(db: &RoverDb, module: AnyRsMod, result: &mut Vec<FileId>) {
        if let AnyRsMod::File(file) = &module
            && let Some(file_id) = RsFile::new(file.clone()).file_id()
        {
            result.push(file_id);
        }
        for child in module.child_modules(db) {
            go(db, child, result);
        }
    }

    let mut result = Vec::new();
    if let Some(crate_root) = crate_.root_mod(db) {
        go(db, AnyRsMod::from(crate_root), &mut result);
    }
    result
}

/// All Rust inspections and the error annotator, with unresolved references reported even
/// without a quick fix.
pub fn set_up_inspections() -> HighlightRequest {
    let inspections: Vec<SmolStr> = rover_ide::inspections::ALL_INSPECTIONS
        .iter()
        .map(|it| SmolStr::new(it.short_name()))
        .collect();
    HighlightRequest {
        annotators: vec![SmolStr::new("RsErrorAnnotator")],
        inspections,
        inspection_options: vec![InspectionOption {
            inspection: SmolStr::new("RsUnresolvedReference"),
            name: SmolStr::new("ignoreWithoutQuickFix"),
            value: serde_json::Value::Bool(false),
        }],
        ..HighlightRequest::default()
    }
}
