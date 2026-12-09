//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/actions/diagnostic/CreateNewGithubIssue.kt

use std::fmt::Write;

use rover_base::experiments::{Experiments, RsExperiments};
use rover_cargo::project::settings::{MacroExpansionEngine, RustProjectSettingsService};
use rover_cargo::toolchain::impl_::RustcVersion;
use rover_core::psi::rs_file::is_rust_file;
use rover_db::RoverDb;

use crate::framework::editor::Editor;
use crate::runconfig::has_cargo_project;

const ISSUE_TEMPLATE: &str = "\
<!--
Hello and thank you for the issue!
If you would like to report a bug, we have added some points below that you can fill out.
Feel free to remove all the irrelevant text to request a new feature.
-->

## Environment

%s

## Problem description


## Steps to reproduce
%s

<!--
Please include as much of your codebase as needed to reproduce the error.
If the relevant files are large, please provide a link to a public repository or a [Gist](https://gist.github.com/).
-->";

const NEW_ISSUE_URL: &str = "https://github.com/intellij-rust/intellij-rust/issues/new";

/// The application the engine runs in, IntelliJ's `ApplicationInfo` and `ApplicationNamesInfo`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct IdeInfo {
    pub full_application_name: String,
    pub edition_name: Option<String>,
    pub build: String,
}

impl IdeInfo {
    pub fn name_and_version(&self) -> String {
        let mut result = self.full_application_name.clone();
        if let Some(edition_name) = &self.edition_name {
            result.push(' ');
            result.push_str(edition_name);
        }
        result.push_str(" (");
        result.push_str(&self.build);
        result.push(')');
        result
    }
}

/// What the bug report says about the environment and the engine cannot find out on its own.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct IssueHostInfo {
    pub plugin_version: String,
    pub ide: IdeInfo,
    pub os: String,
}

/// Opens the pre-filled "new issue" page of the GitHub repository.
pub struct CreateNewGithubIssue;

impl CreateNewGithubIssue {
    /// Whether the action is enabled and visible.
    pub fn is_enabled_and_visible(db: &RoverDb) -> bool {
        has_cargo_project(db)
    }

    /// The link to open in a browser, `None` if the action is not available.
    pub fn issue_link(
        db: &RoverDb,
        editor: Option<&Editor>,
        host: &IssueHostInfo,
    ) -> Option<String> {
        let cargo_projects = db.cargo_projects()?;
        let toolchain_version = cargo_projects
            .all_projects()
            .iter()
            .find_map(|project| project.rustc_info()?.version.as_ref().map(display_text));
        let macro_expansion_state = match db
            .service::<RustProjectSettingsService>()
            .macro_expansion_engine()
        {
            MacroExpansionEngine::Disabled => "disabled",
            _ => "enabled",
        };
        let code_snippet = editor
            .map(|editor| code_example(db, editor))
            .unwrap_or_default();

        let environment_info = build_environment_info(
            &host.plugin_version,
            toolchain_version.as_deref(),
            &host.ide.name_and_version(),
            &host.os,
            macro_expansion_state,
            additional_experimental_features().as_deref(),
        );
        let body = format_issue(&environment_info, &code_snippet);
        Some(format!(
            "{NEW_ISSUE_URL}?body={}",
            encode_uri_component(&body)
        ))
    }
}

fn format_issue(environment_info: &str, code_snippet: &str) -> String {
    let mut parts = ISSUE_TEMPLATE.split("%s");
    let mut result = String::new();
    result.push_str(parts.next().unwrap_or_default());
    result.push_str(environment_info);
    result.push_str(parts.next().unwrap_or_default());
    result.push_str(code_snippet);
    result.push_str(parts.next().unwrap_or_default());
    result
}

fn build_environment_info(
    plugin_version: &str,
    toolchain_version: Option<&str>,
    ide_name_and_version: &str,
    os: &str,
    macro_expansion_state: &str,
    additional_experimental_features: Option<&str>,
) -> String {
    let mut result = format!(
        "* **IntelliJ Rust plugin version:** {plugin_version}\n\
         * **Rust toolchain version:** {}\n\
         * **IDE name and version:** {ide_name_and_version}\n\
         * **Operating system:** {os}\n\
         * **Macro expansion:** {macro_expansion_state}",
        toolchain_version.unwrap_or("null"),
    );
    if let Some(features) = additional_experimental_features {
        let _ = write!(
            result,
            "\n* **Additional experimental features:** {features}"
        );
    }
    result
}

/// Collects additional (disabled in stable releases) experimental features enabled by user.
fn additional_experimental_features() -> Option<String> {
    let features: Vec<&str> = RsExperiments::ALL
        .iter()
        .filter(|feature| !feature.enabled_in_stable)
        .map(|feature| feature.id)
        .filter(|id| Experiments::is_feature_enabled(id))
        .collect();
    (!features.is_empty()).then(|| features.join(", "))
}

fn display_text(version: &RustcVersion) -> String {
    let mut result = version.semver.to_string();
    if let Some(commit_hash) = &version.commit_hash {
        result.push_str(" (");
        result.extend(commit_hash.chars().take(9));
        if let Some(commit_date) = &version.commit_date {
            let _ = write!(result, " {commit_date}");
        }
        result.push(')');
    }
    result.push(' ');
    result.push_str(&version.host);
    result
}

fn code_example(db: &RoverDb, editor: &Editor) -> String {
    let is_rust = db
        .file_path(editor.file_id())
        .is_some_and(|path| is_rust_file(&path));
    if !is_rust {
        return String::new();
    }
    match editor.selected_text() {
        Some(selected_code) => format!("```rust\n{selected_code}\n```"),
        None => String::new(),
    }
}

/// `encodeURIComponent`: everything except `A-Z a-z 0-9 - _ . ! ~ * ' ( )` is percent-encoded.
fn encode_uri_component(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            result.push(char::from(byte));
        } else {
            let _ = write!(result, "%{byte:02X}");
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uri_component_encoding() {
        assert_eq!(encode_uri_component("a b/ü\n(x)"), "a%20b%2F%C3%BC%0A(x)");
    }

    #[test]
    fn environment_info_without_extra_features() {
        let info = build_environment_info("1", None, "IDE (1.2)", "Linux", "enabled", None);
        assert_eq!(
            info,
            "* **IntelliJ Rust plugin version:** 1\n\
             * **Rust toolchain version:** null\n\
             * **IDE name and version:** IDE (1.2)\n\
             * **Operating system:** Linux\n\
             * **Macro expansion:** enabled"
        );
    }

    #[test]
    fn issue_template_is_filled_in_order() {
        let issue = format_issue("ENV %s", "CODE");
        assert!(issue.contains("## Environment\n\nENV %s\n\n## Problem description"));
        assert!(issue.contains("## Steps to reproduce\nCODE\n\n<!--"));
    }
}
