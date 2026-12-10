//! The test binaries reported by `cargo nextest list --message-format json`, and the debuggee
//! processes running their tests without nextest.

use std::collections::BTreeMap;

use camino::Utf8PathBuf;
use indexmap::IndexMap;
use serde::Deserialize;

use crate::runconfig::nextest::events::NextestTestId;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "kebab-case")]
struct ListSummary {
    /// `cargo nextest list`
    #[serde(default)]
    rust_suites: BTreeMap<String, SuiteSummary>,
    /// `cargo nextest list --list-type binaries-only`
    #[serde(default)]
    rust_binaries: BTreeMap<String, BinarySummary>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "kebab-case")]
struct BinarySummary {
    binary_id: String,
    binary_name: String,
    kind: String,
    binary_path: Utf8PathBuf,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "kebab-case")]
struct SuiteSummary {
    package_name: String,
    #[serde(flatten)]
    binary: BinarySummary,
    cwd: Utf8PathBuf,
    #[serde(default, rename = "testcases")]
    test_cases: BTreeMap<String, TestCaseSummary>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "kebab-case")]
struct TestCaseSummary {
    ignored: bool,
    filter_match: FilterMatchSummary,
}

#[derive(Debug, Deserialize)]
struct FilterMatchSummary {
    status: String,
}

/// A test binary built by nextest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NextestTestBinary {
    pub binary_id: String,
    pub package_name: String,
    pub binary_name: String,
    pub kind: String,
    pub binary_path: Utf8PathBuf,
    /// The directory nextest runs the tests in, the root of the package; unknown for a list of
    /// binaries only.
    pub cwd: Option<Utf8PathBuf>,
    pub test_cases: Vec<NextestTestCase>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NextestTestCase {
    pub name: String,
    pub ignored: bool,
    /// Whether the test is selected by the filters of the list command.
    pub matches: bool,
}

/// A process to start under a debugger: a test binary running one of its tests, or all of
/// them, the way nextest would run it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NextestDebugTarget {
    pub label: String,
    pub test: Option<NextestTestId>,
    pub program: Utf8PathBuf,
    pub args: Vec<String>,
    pub cwd: Option<Utf8PathBuf>,
    pub env: IndexMap<String, String>,
}

/// Parses the JSON output of `cargo nextest list --message-format json`, with or without
/// `--list-type binaries-only`.
pub fn parse_nextest_list(json: &str) -> Result<Vec<NextestTestBinary>, serde_json::Error> {
    let summary: ListSummary = serde_json::from_str(json)?;
    let suites = summary.rust_suites.into_values().map(|suite| {
        let test_cases = suite
            .test_cases
            .into_iter()
            .map(|(name, case)| NextestTestCase {
                name,
                ignored: case.ignored,
                matches: case.filter_match.status == "matches",
            })
            .collect();
        NextestTestBinary {
            binary_id: suite.binary.binary_id,
            package_name: suite.package_name,
            binary_name: suite.binary.binary_name,
            kind: suite.binary.kind,
            binary_path: suite.binary.binary_path,
            cwd: Some(suite.cwd),
            test_cases,
        }
    });
    let binaries = summary
        .rust_binaries
        .into_values()
        .map(|binary| NextestTestBinary {
            package_name: binary
                .binary_id
                .split("::")
                .next()
                .unwrap_or_default()
                .to_owned(),
            binary_id: binary.binary_id,
            binary_name: binary.binary_name,
            kind: binary.kind,
            binary_path: binary.binary_path,
            cwd: None,
            test_cases: Vec::new(),
        });
    Ok(suites.chain(binaries).collect())
}

impl NextestTestBinary {
    /// The process running `test` of the binary, or all its tests.
    pub fn debug_target(&self, test: Option<&NextestTestCase>) -> NextestDebugTarget {
        let mut args = Vec::new();
        if let Some(test) = test {
            args.extend([test.name.clone(), "--exact".to_owned()]);
            if test.ignored {
                args.push("--include-ignored".to_owned());
            }
        }
        args.push("--nocapture".to_owned());
        let mut env = IndexMap::new();
        if let Some(cwd) = &self.cwd {
            env.insert("CARGO_MANIFEST_DIR".to_owned(), cwd.to_string());
        }
        NextestDebugTarget {
            label: match test {
                Some(test) => format!("{} {}", self.binary_id, test.name),
                None => self.binary_id.clone(),
            },
            test: test.map(|test| NextestTestId {
                binary_id: self.binary_id.clone(),
                test_name: test.name.clone(),
            }),
            program: self.binary_path.clone(),
            args,
            cwd: self.cwd.clone(),
            env,
        }
    }

    /// The processes running each test of the binary selected by the list filters.
    pub fn debug_targets(&self) -> Vec<NextestDebugTarget> {
        self.test_cases
            .iter()
            .filter(|test| test.matches)
            .map(|test| self.debug_target(Some(test)))
            .collect()
    }
}

/// The processes running each selected test of `binaries`.
pub fn nextest_debug_targets(binaries: &[NextestTestBinary]) -> Vec<NextestDebugTarget> {
    binaries
        .iter()
        .flat_map(NextestTestBinary::debug_targets)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEST_LIST: &str = r#"{
        "rust-build-meta": { "target-directory": "/w/target", "base-output-directories": ["debug"], "non-test-binaries": {}, "linked-paths": [] },
        "test-count": 3,
        "rust-suites": {
            "http": {
                "package-name": "http",
                "binary-id": "http",
                "binary-name": "http",
                "package-id": "path+file:///w/http#0.1.0",
                "kind": "lib",
                "binary-path": "/w/target/debug/deps/http-0123",
                "build-platform": "target",
                "cwd": "/w/http",
                "status": "listed",
                "testcases": {
                    "tests::parses_header": { "kind": "test", "ignored": false, "filter-match": { "status": "matches" } },
                    "tests::slow": { "kind": "test", "ignored": true, "filter-match": { "status": "matches" } },
                    "tests::other": { "kind": "test", "ignored": false, "filter-match": { "status": "mismatch", "reason": "string" } }
                }
            },
            "http::bin/server": {
                "package-name": "http",
                "binary-id": "http::bin/server",
                "binary-name": "server",
                "package-id": "path+file:///w/http#0.1.0",
                "kind": "bin",
                "binary-path": "/w/target/debug/deps/server-4567",
                "build-platform": "target",
                "cwd": "/w/http",
                "status": "skipped",
                "testcases": {}
            }
        }
    }"#;

    #[test]
    fn parses_test_lists() {
        let binaries = parse_nextest_list(TEST_LIST).unwrap();
        assert_eq!(binaries.len(), 2);
        let http = &binaries[0];
        assert_eq!(http.binary_id, "http");
        assert_eq!(http.kind, "lib");
        assert_eq!(http.cwd.as_deref(), Some("/w/http".into()));
        assert_eq!(
            http.test_cases,
            [
                NextestTestCase {
                    name: "tests::other".to_owned(),
                    ignored: false,
                    matches: false,
                },
                NextestTestCase {
                    name: "tests::parses_header".to_owned(),
                    ignored: false,
                    matches: true,
                },
                NextestTestCase {
                    name: "tests::slow".to_owned(),
                    ignored: true,
                    matches: true,
                },
            ]
        );
        assert_eq!(binaries[1].binary_name, "server");
    }

    #[test]
    fn debugs_selected_tests() {
        let binaries = parse_nextest_list(TEST_LIST).unwrap();
        let targets = nextest_debug_targets(&binaries);
        assert_eq!(targets.len(), 2);
        assert_eq!(
            targets[0],
            NextestDebugTarget {
                label: "http tests::parses_header".to_owned(),
                test: Some(NextestTestId {
                    binary_id: "http".to_owned(),
                    test_name: "tests::parses_header".to_owned(),
                }),
                program: "/w/target/debug/deps/http-0123".into(),
                args: vec![
                    "tests::parses_header".to_owned(),
                    "--exact".to_owned(),
                    "--nocapture".to_owned()
                ],
                cwd: Some("/w/http".into()),
                env: IndexMap::from([("CARGO_MANIFEST_DIR".to_owned(), "/w/http".to_owned())]),
            }
        );
        assert_eq!(
            targets[1].args,
            ["tests::slow", "--exact", "--include-ignored", "--nocapture"]
        );
    }

    #[test]
    fn parses_binary_lists() {
        let binaries = parse_nextest_list(
            r#"{
                "rust-build-meta": {},
                "rust-binaries": {
                    "http-api::api": {
                        "binary-id": "http-api::api",
                        "binary-name": "api",
                        "package-id": "path+file:///w/api#0.1.0",
                        "kind": "test",
                        "binary-path": "/w/target/debug/deps/api-89ab",
                        "build-platform": "target"
                    }
                }
            }"#,
        )
        .unwrap();
        assert_eq!(binaries[0].package_name, "http-api");
        let target = binaries[0].debug_target(None);
        assert_eq!(target.label, "http-api::api");
        assert_eq!(target.program, "/w/target/debug/deps/api-89ab");
        assert_eq!(target.args, ["--nocapture"]);
        assert_eq!(target.cwd, None);
        assert!(nextest_debug_targets(&binaries).is_empty());
    }
}
