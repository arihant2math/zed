//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsExternalLinterInspection.kt

use std::sync::Arc;

use camino::Utf8PathBuf;
use dashmap::DashSet;
use indexmap::IndexMap;
use rover_base::bundle::RsBundle;
use rover_base::cancel::{CancellationToken, check_canceled_current};
use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_base::user_data::{Key, UserDataMap};
use rover_cargo::project::model::CargoProject;
use rover_cargo::project::settings::{
    RsExternalLinterProjectSettingsService, RustProjectSettingsService, toolchain,
};
use rover_cargo::project::workspace::PackageOrigin;
use rover_cargo::toolchain::impl_::rustc_message::Applicability;
use rover_cargo::toolchain::tools::cargo::CargoCheckArgs;
use rover_core::crate_::CrateExt;
use rover_core::psi::ext::rs_element::RsElementExt;
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::red::SyntaxElement;

use crate::annotator::RsExternalLinterResult;
use crate::annotator::rs_external_linter_utils::{
    RsExternalLinterUtils, RsExternalLinterUtilsExt, create_disposable_on_any_psi_change,
};
use crate::framework::annotator::{
    Annotation, HighlightSeverity, ProblemDescriptor, ProblemHighlightType,
};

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
        let is_workspace_file = file
            .containing_crate(db)
            .as_not_fake()
            .is_some_and(|crate_| crate_.origin() == PackageOrigin::Workspace);
        if !is_workspace_file {
            return;
        }
        let Some(file_id) = file.file_id() else {
            return;
        };
        let Some(analyzed_files) = global_context.get(&ANALYZED_FILES) else {
            return;
        };
        analyzed_files.insert(file_id);
    }

    /// Runs the linter on the Cargo projects of the recorded files (again if the code changes
    /// meanwhile) and returns the problems in the recorded files, grouped by file.
    pub fn inspection_finished(
        &self,
        db: &RoverDb,
        global_context: &UserDataMap,
    ) -> IndexMap<FileId, Vec<ProblemDescriptor>> {
        let mut problems = IndexMap::new();
        let Some(analyzed_files) = global_context.get(&ANALYZED_FILES) else {
            return problems;
        };

        loop {
            let disposable = create_disposable_on_any_psi_change(db);
            let cargo_projects = cargo_projects_to_check(db, &analyzed_files);
            let annotation_results: Vec<RsExternalLinterResult> = std::thread::scope(|scope| {
                let handles: Vec<_> = cargo_projects
                    .iter()
                    .map(|cargo_project| {
                        let disposable = disposable.clone();
                        scope.spawn(move || check_project_lazily(db, cargo_project, disposable))
                    })
                    .collect();
                handles
                    .into_iter()
                    .filter_map(|handle| match handle.join() {
                        Ok(result) => result,
                        Err(payload) => std::panic::resume_unwind(payload),
                    })
                    .collect()
            });

            check_canceled_current();
            if disposable.is_cancelled() {
                continue;
            }
            if annotation_results.len() == cargo_projects.len() {
                for annotation_result in &annotation_results {
                    let descriptors =
                        get_problem_descriptors(db, &analyzed_files, annotation_result);
                    add_problem_descriptors(&mut problems, descriptors);
                }
            }
            return problems;
        }
    }
}

/// Runs the linter on `cargo_project`; `None` if the toolchain is not configured or the
/// linter fails.
fn check_project_lazily(
    db: &RoverDb,
    cargo_project: &CargoProject,
    disposable: CancellationToken,
) -> Option<RsExternalLinterResult> {
    let toolchain = toolchain(&db.service::<RustProjectSettingsService>())?;
    let settings = db.service::<RsExternalLinterProjectSettingsService>();
    let args = CargoCheckArgs::for_cargo_project(
        cargo_project.working_directory(),
        db.service::<RustProjectSettingsService>()
            .compile_all_targets(),
        settings.tool(),
        &settings.additional_arguments(),
        settings.channel(),
        settings.envs(),
    );
    let result = RsExternalLinterUtils::check_lazily(
        db,
        toolchain,
        disposable,
        cargo_project.working_directory(),
        args,
    );
    (**result).clone()
}

/// The Cargo projects to run the linter on: the only project of the workspace, otherwise the
/// projects of the analyzed files.
fn cargo_projects_to_check(
    db: &RoverDb,
    analyzed_files: &DashSet<FileId>,
) -> Vec<Arc<CargoProject>> {
    let Some(cargo_projects) = db.cargo_projects() else {
        return Vec::new();
    };
    let mut all_projects = cargo_projects.all_projects();
    if all_projects.len() == 1 {
        return all_projects;
    }
    all_projects.clear();
    let mut files: Vec<FileId> = analyzed_files.iter().map(|file| *file).collect();
    files.sort_unstable();
    let mut projects: IndexMap<Utf8PathBuf, Arc<CargoProject>> = IndexMap::new();
    for file_id in files {
        let cargo_project =
            RsFile::from_file_id(db, file_id).and_then(|file| file.cargo_project(db));
        if let Some(cargo_project) = cargo_project {
            projects
                .entry(cargo_project.manifest().to_owned())
                .or_insert(cargo_project);
        }
    }
    projects.into_values().collect()
}

/// The machine-applicable linter messages for the analyzed files, with the files they are in.
fn get_problem_descriptors(
    db: &RoverDb,
    analyzed_files: &DashSet<FileId>,
    annotation_result: &RsExternalLinterResult,
) -> Vec<(FileId, ProblemDescriptor)> {
    let mut files: Vec<FileId> = analyzed_files.iter().map(|file| *file).collect();
    files.sort_unstable();
    let mut descriptors = Vec::new();
    for file_id in files {
        let Some(file) = RsFile::from_file_id(db, file_id) else {
            continue;
        };
        let mut highlights = Vec::new();
        highlights.add_highlights_for_file(
            db,
            &file,
            annotation_result,
            Applicability::MachineApplicable,
        );
        descriptors.extend(
            highlights
                .into_iter()
                .filter_map(|highlight| to_problem_descriptor(db, &file, highlight))
                .map(|descriptor| (file_id, descriptor)),
        );
    }
    descriptors
}

/// Converts a highlight of `file` to a problem; highlights without a message or range to show,
/// and informational ones, are skipped.
fn to_problem_descriptor(
    db: &RoverDb,
    file: &RsFile,
    highlight: Annotation,
) -> Option<ProblemDescriptor> {
    let message = highlight.message?;
    let range = highlight.range;
    if highlight.severity == HighlightSeverity::Information
        || range.is_empty() && !highlight.after_end_of_line
    {
        return None;
    }

    let root = file.syntax_node(db);
    let root = root.syntax();
    let element_range = if range.is_empty() {
        TextRange::new(range.start().checked_sub(TextSize::new(1))?, range.end())
    } else {
        range
    };
    if !root.text_range().contains_range(element_range) {
        return None;
    }
    let element = match root.covering_element(element_range) {
        SyntaxElement::Node(node) => node,
        SyntaxElement::Token(token) => token.parent()?,
    };

    let mut descriptor = ProblemDescriptor::new(
        range,
        message,
        convert_severity(highlight.severity),
        highlight.fixes,
    );
    descriptor.element = Some(element.node_key());
    descriptor.after_end_of_line = highlight.after_end_of_line;
    Some(descriptor)
}

fn convert_severity(severity: HighlightSeverity) -> ProblemHighlightType {
    match severity {
        HighlightSeverity::Error => ProblemHighlightType::Error,
        HighlightSeverity::Warning => ProblemHighlightType::Warning,
        HighlightSeverity::Information => ProblemHighlightType::Information,
        HighlightSeverity::WeakWarning | HighlightSeverity::TextAttributes => {
            ProblemHighlightType::WeakWarning
        }
    }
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
