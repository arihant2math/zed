//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/console/RsConsoleFolding.kt

use rover_cargo::project::workspace::PackageOrigin;
use rover_core::resolve::name_resolution::split_absolute_path;
use rover_db::RoverDb;

use crate::runconfig::filters::{
    FilterUtils, RegexpFileLinkFilter, RsBacktraceFilter, RsBacktraceItemFilter,
};

/// Folds backtrace items (function names and source code locations) that do not belong to the
/// user's workspace.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsConsoleFolding;

impl RsConsoleFolding {
    pub fn get_placeholder_text(&self, _db: &RoverDb, lines: &[String]) -> Option<String> {
        // We assume that each stacktrace record has two lines (function name and source code location).
        // Single line folds also cannot be re-folded after they are opened as of 2020.2
        if lines.len() < 2 {
            return None;
        }

        let count = lines.len() / 2;
        let call_text = if count == 1 { "call" } else { "calls" };
        Some(format!("<{count} internal {call_text}>"))
    }

    pub fn should_fold_line(&self, db: &RoverDb, line: &str) -> bool {
        let Some(cargo_projects) = db.cargo_projects() else {
            return false;
        };
        let projects = cargo_projects.all_projects();

        let function_name_found = projects.iter().any(|project| {
            let Some(record) = RsBacktraceItemFilter::parse_backtrace_record(line) else {
                return false;
            };
            let func = FilterUtils::normalize_function_path(&record.function_name);
            let Some(workspace) = project.workspace() else {
                return false;
            };
            let Some((pkg_name, _)) = split_absolute_path(&func) else {
                return true;
            };
            let Some(pkg) = workspace.find_package_by_name(pkg_name, None) else {
                return true;
            };
            pkg.origin() != PackageOrigin::Workspace
        });
        if function_name_found {
            return true;
        }

        projects.iter().any(|project| {
            let Some(dir) = project.workspace_root_dir().or_else(|| project.root_dir()) else {
                return false;
            };
            let filter = RegexpFileLinkFilter::new(dir.clone(), RsBacktraceFilter::LINE_REGEX);

            let Some(captures) = filter.match_line(line) else {
                return false;
            };
            let Some(file_path) = captures.get(1) else {
                return false;
            };
            let system_independent_path = file_path.as_str().replace('\\', "/");

            let Some(dir_file) = db.vfs().find_file(&dir) else {
                return false;
            };
            dir_file
                .find_file_by_relative_path(&system_independent_path)
                .is_none()
        })
    }

    pub fn should_be_attached_to_the_previous_line(&self) -> bool {
        false
    }
}
