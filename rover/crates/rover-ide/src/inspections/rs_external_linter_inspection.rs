//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsExternalLinterInspection.kt

use dashmap::DashSet;
use indexmap::IndexMap;
use rover_base::bundle::RsBundle;
use rover_base::ids::FileId;
use rover_base::user_data::{Key, UserDataMap};
use rover_cargo::project::model::CargoProject;
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;

use crate::annotator::RsExternalLinterResult;
use crate::framework::annotator::{HighlightSeverity, ProblemDescriptor};

/// Runs the external linter (`cargo check` or `cargo clippy`) on the Cargo projects of the
/// inspected files in batch mode and reports its messages for those files.
///
/// A batch run calls [`RsExternalLinterInspection::inspection_started`], then
/// [`RsExternalLinterInspection::check_file`] for every inspected file, and finally
/// [`RsExternalLinterInspection::inspection_finished`], all with the same global context.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsExternalLinterInspection;

/// The workspace files inspected in a batch run.
static ANALYZED_FILES: Key<DashSet<FileId>> = Key::new("ANALYZED_FILES");

impl RsExternalLinterInspection {
    pub const SHORT_NAME: &'static str = "RsExternalLinter";

    pub fn short_name(&self) -> &'static str {
        Self::SHORT_NAME
    }

    pub fn display_name(&self) -> String {
        RsBundle::message("external.linter", &[])
    }

    pub fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::Error
    }

    pub fn is_enabled_by_default(&self) -> bool {
        true
    }

    pub fn inspection_started(&self, global_context: &UserDataMap) {
        global_context.put(&ANALYZED_FILES, DashSet::new());
    }

    /// Records `file` to be analyzed if it belongs to a workspace package.
    pub fn check_file(&self, db: &RoverDb, file: &RsFile, global_context: &UserDataMap) {
        todo!()
    }

    /// Runs the linter on the Cargo projects of the recorded files (again if the code changes
    /// meanwhile) and returns the problems in the recorded files, grouped by file.
    pub fn inspection_finished(
        &self,
        db: &RoverDb,
        global_context: &UserDataMap,
    ) -> IndexMap<FileId, Vec<ProblemDescriptor>> {
        todo!()
    }
}

/// Runs the linter on `cargo_project`; `None` if the toolchain is not configured or the
/// linter fails.
fn check_project_lazily(
    db: &RoverDb,
    cargo_project: &CargoProject,
) -> Option<RsExternalLinterResult> {
    todo!()
}

/// The machine-applicable linter messages for the analyzed files, with the files they are in.
fn get_problem_descriptors(
    db: &RoverDb,
    analyzed_files: &DashSet<FileId>,
    annotation_result: &RsExternalLinterResult,
) -> Vec<(FileId, ProblemDescriptor)> {
    todo!()
}

/// Adds `descriptors` to the problems of their files.
fn add_problem_descriptors(
    problems: &mut IndexMap<FileId, Vec<ProblemDescriptor>>,
    descriptors: Vec<(FileId, ProblemDescriptor)>,
) {
    for (file, descriptor) in descriptors {
        problems.entry(file).or_default().push(descriptor);
    }
}
