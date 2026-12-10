//! Ported from intellij-rust: src/test/kotlin/org/rust/TestCase.kt
//! Ported from intellij-rust: src/test/kotlin/org/rust/RsTestCase.kt
//! Ported from intellij-rust: src/test/kotlin/org/rust/utils.kt
//! Ported from intellij-rust: src/test/kotlin/org/rust/common.kt
//! Ported from intellij-rust: src/test/kotlin/org/rust/test/util/RsTestJsonPrettyPrinter.kt
//!
//! Small helpers shared by the whole harness: Kotlin string functions the fixtures rely on,
//! test data locations, assertions and Cargo project accessors.

use std::io;
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rover_cargo::project::model::{CargoProject, CargoProjectsService};
use rover_cargo::project::workspace::{
    CargoWorkspace, FeatureName, FeatureState, Package, PackageFeature,
};
use rustc_hash::FxHashSet;
use serde::Serialize;
use serde_json::ser::Formatter;

/// `TestCase.testResourcesPath`, relative to the intellij-rust checkout.
pub const TEST_RESOURCES_PATH: &str = "src/test/resources";

/// The file extension of Rust test data files, `RsTestCase.testFileExtension`.
pub const RS_TEST_FILE_EXTENSION: &str = "rs";

/// The intellij-rust checkout the external fixtures are read from: `$INTELLIJ_RUST_ROOT`, or
/// `~/src/intellij-rust`.
pub fn intellij_rust_root() -> PathBuf {
    if let Some(root) = std::env::var_os("INTELLIJ_RUST_ROOT") {
        return PathBuf::from(root);
    }
    let home = std::env::var_os("HOME").unwrap_or_default();
    Path::new(&home).join("src/intellij-rust")
}

/// `src/test/resources` of the intellij-rust checkout.
pub fn test_resources_dir() -> PathBuf {
    intellij_rust_root().join(TEST_RESOURCES_PATH)
}

/// The `rover/` workspace directory.
pub fn rover_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("invariant: the harness crate lives in rover/crates/")
        .to_path_buf()
}

/// `rover/testdata/intellij`, the extracted test corpus.
pub fn intellij_testdata_dir() -> PathBuf {
    rover_root().join("testdata/intellij")
}

/// `TestCase.camelOrWordsToSnake`: `test foo bar` becomes `test_foo_bar`, `testFooBar` becomes
/// `test_foo_bar`.
pub fn camel_or_words_to_snake(name: &str) -> String {
    if name.contains(' ') {
        return name.trim().replace(' ', "_");
    }
    let mut result = String::with_capacity(name.len() + 4);
    for (index, c) in name.char_indices() {
        if c.is_uppercase() && index > 0 {
            result.push('_');
        }
        result.extend(c.to_lowercase());
    }
    result
}

/// Kotlin's `String.lines()`: splits on `\r\n`, `\n` and `\r`.
pub fn kotlin_lines(text: &str) -> Vec<&str> {
    let mut lines = Vec::new();
    let mut start = 0;
    let bytes = text.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'\n' => {
                lines.push(&text[start..index]);
                start = index + 1;
            }
            b'\r' => {
                lines.push(&text[start..index]);
                if bytes.get(index + 1) == Some(&b'\n') {
                    index += 1;
                }
                start = index + 1;
            }
            _ => {}
        }
        index += 1;
    }
    lines.push(&text[start..]);
    lines
}

fn is_blank(line: &str) -> bool {
    line.chars().all(char::is_whitespace)
}

fn indent_width(line: &str) -> usize {
    line.char_indices()
        .find(|(_, c)| !c.is_whitespace())
        .map_or(line.len(), |(index, _)| index)
}

/// Kotlin's `String.trimIndent()`: removes the common minimal indent of all non-blank lines and
/// a blank first and last line.
pub fn trim_indent(text: &str) -> String {
    let lines = kotlin_lines(text);
    let min_indent = lines
        .iter()
        .filter(|line| !is_blank(line))
        .map(|line| line.chars().take_while(|c| c.is_whitespace()).count())
        .min()
        .unwrap_or(0);
    let last = lines.len() - 1;
    let kept: Vec<String> = lines
        .iter()
        .enumerate()
        .filter(|&(index, line)| !((index == 0 || index == last) && is_blank(line)))
        .map(|(_, line)| line.chars().skip(min_indent).collect())
        .collect();
    kept.join("\n")
}

/// Kotlin's `String.prependIndent(indent)`: prefixes every line with `indent`, replacing blank
/// lines shorter than `indent` with it.
pub fn prepend_indent(text: &str, indent: &str) -> String {
    kotlin_lines(text)
        .iter()
        .map(|line| {
            if !is_blank(line) {
                format!("{indent}{line}")
            } else if line.chars().count() < indent.chars().count() {
                indent.to_owned()
            } else {
                (*line).to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// `StringUtil.equalsIgnoreWhitespaces`.
pub fn equals_ignore_whitespaces(a: &str, b: &str) -> bool {
    a.chars()
        .filter(|it| !it.is_whitespace())
        .eq(b.chars().filter(|it| !it.is_whitespace()))
}

/// Kotlin's `String.trimMargin()` with the `|` margin prefix.
pub fn trim_margin(text: &str) -> String {
    let lines = kotlin_lines(text);
    let last = lines.len() - 1;
    lines
        .iter()
        .enumerate()
        .filter(|&(index, line)| !((index == 0 || index == last) && is_blank(line)))
        .map(|(_, line)| {
            let start = indent_width(line);
            match line[start..].strip_prefix('|') {
                Some(rest) => rest.to_owned(),
                None => (*line).to_owned(),
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// `StringUtil.convertLineSeparators`: turns `\r\n` and `\r` into `\n`.
pub fn convert_line_separators(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// `UsefulTestCase.assertSameLines`: compares texts ignoring the kind of line separators.
#[track_caller]
pub fn assert_same_lines(expected: &str, actual: &str) {
    let expected = convert_line_separators(expected);
    let actual = convert_line_separators(actual);
    assert!(
        expected == actual,
        "texts differ\n--- expected\n{expected}\n--- actual\n{actual}\n---"
    );
}

/// `UsefulTestCase.assertSameElements`: `actual` and `expected` have the same size and the same
/// elements, in any order.
#[track_caller]
pub fn assert_same_elements<T: Eq + std::hash::Hash + std::fmt::Display>(
    actual: &[T],
    expected: &[T],
) {
    fn as_set<T: Eq + std::hash::Hash>(items: &[T]) -> std::collections::HashSet<&T> {
        items.iter().collect()
    }
    if actual.len() != expected.len() || as_set(actual) != as_set(expected) {
        let lines = |items: &[T]| {
            items
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("\n")
        };
        panic!(
            "elements differ\n--- expected\n{}\n--- actual\n{}\n---",
            lines(expected),
            lines(actual)
        );
    }
}

/// `UsefulTestCase.assertSameLinesWithFile`: compares `actual` with the contents of
/// `expected_file`. With `ROVER_OVERWRITE_TEST_DATA` set, a missing file is written instead.
#[track_caller]
pub fn assert_same_lines_with_file(expected_file: &Path, actual: &str) {
    match std::fs::read_to_string(expected_file) {
        Ok(expected) => assert_same_lines(expected.trim_end(), actual.trim_end()),
        Err(error) => {
            if std::env::var_os("ROVER_OVERWRITE_TEST_DATA").is_some() {
                std::fs::write(expected_file, actual).unwrap_or_else(|error| {
                    panic!("cannot write {}: {error}", expected_file.display())
                });
            } else {
                panic!(
                    "cannot read the expected file {}: {error}\nactual:\n{actual}",
                    expected_file.display()
                );
            }
        }
    }
}

/// `expect<X>`: runs `f` and fails unless it panics. Returns the panic message.
#[track_caller]
pub fn expect_panic(f: impl FnOnce()) -> String {
    match panic::catch_unwind(AssertUnwindSafe(f)) {
        Ok(()) => panic!("No panic was raised during the test"),
        Err(payload) => panic_message(payload.as_ref()),
    }
}

/// `expect<T> { ... }`: `f` must fail, and its failure message is returned. Engine parts that
/// are not wired or not supported are not failures of the test and propagate.
pub fn expect_failure(f: impl FnOnce()) -> String {
    match panic::catch_unwind(AssertUnwindSafe(f)) {
        Ok(()) => panic!("No exception was thrown during the test"),
        Err(payload) if payload.is::<crate::hooks::HookError>() => panic::resume_unwind(payload),
        Err(payload) => panic_message(payload.as_ref()),
    }
}

/// The message of a panic payload.
pub fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(message) = payload.downcast_ref::<String>() {
        message.clone()
    } else if let Some(message) = payload.downcast_ref::<&str>() {
        (*message).to_owned()
    } else {
        "<non-string panic>".to_owned()
    }
}

/// Serializes `value` like `RsTestJsonPrettyPrinter`: Jackson's default pretty printer with
/// `": "` separators and two-space object indentation, arrays on a single line.
pub fn to_test_pretty_json<T: Serialize + ?Sized>(value: &T) -> String {
    let mut out = Vec::new();
    let mut serializer =
        serde_json::Serializer::with_formatter(&mut out, TestJsonFormatter::default());
    value
        .serialize(&mut serializer)
        .unwrap_or_else(|error| panic!("cannot serialize to JSON: {error}"));
    String::from_utf8(out).expect("serde_json writes UTF-8")
}

#[derive(Default)]
struct TestJsonFormatter {
    /// Whether each open object has an entry yet.
    objects: Vec<bool>,
}

impl TestJsonFormatter {
    fn write_indent<W: ?Sized + io::Write>(&self, writer: &mut W) -> io::Result<()> {
        writer.write_all(b"\n")?;
        for _ in 0..self.objects.len() {
            writer.write_all(b"  ")?;
        }
        Ok(())
    }
}

impl Formatter for TestJsonFormatter {
    fn begin_array<W: ?Sized + io::Write>(&mut self, writer: &mut W) -> io::Result<()> {
        writer.write_all(b"[")
    }

    fn end_array<W: ?Sized + io::Write>(&mut self, writer: &mut W) -> io::Result<()> {
        writer.write_all(b" ]")
    }

    fn begin_array_value<W: ?Sized + io::Write>(
        &mut self,
        writer: &mut W,
        first: bool,
    ) -> io::Result<()> {
        writer.write_all(if first { b" " } else { b", " })
    }

    fn begin_object<W: ?Sized + io::Write>(&mut self, writer: &mut W) -> io::Result<()> {
        self.objects.push(false);
        writer.write_all(b"{")
    }

    fn end_object<W: ?Sized + io::Write>(&mut self, writer: &mut W) -> io::Result<()> {
        if self.objects.pop() == Some(true) {
            self.write_indent(writer)?;
            writer.write_all(b"}")
        } else {
            writer.write_all(b" }")
        }
    }

    fn begin_object_key<W: ?Sized + io::Write>(
        &mut self,
        writer: &mut W,
        first: bool,
    ) -> io::Result<()> {
        if let Some(has_entries) = self.objects.last_mut() {
            *has_entries = true;
        }
        if !first {
            writer.write_all(b",")?;
        }
        self.write_indent(writer)
    }

    fn begin_object_value<W: ?Sized + io::Write>(&mut self, writer: &mut W) -> io::Result<()> {
        writer.write_all(b": ")
    }
}

/// `CargoProjectsService.singleProject()`.
pub fn single_project(service: &dyn CargoProjectsService) -> Arc<CargoProject> {
    let mut projects = service.all_projects();
    match projects.len() {
        0 => panic!("No cargo projects found"),
        1 => projects.pop().expect("invariant: one project"),
        _ => panic!(
            "Expected single cargo project, found multiple: {:?}",
            projects.iter().map(|it| it.manifest()).collect::<Vec<_>>()
        ),
    }
}

/// `CargoProject.workspaceOrFail()`.
pub fn workspace_or_fail(project: &CargoProject) -> CargoWorkspace {
    project.workspace().cloned().unwrap_or_else(|| {
        panic!(
            "Failed to get cargo workspace. Status: {:?}",
            project.workspace_status()
        )
    })
}

/// `CargoProjectsService.singleWorkspace()`.
pub fn single_workspace(service: &dyn CargoProjectsService) -> CargoWorkspace {
    workspace_or_fail(&single_project(service))
}

/// `CargoProjectsService.singlePackage(name)`.
pub fn single_package(service: &dyn CargoProjectsService, name: &str) -> Package {
    let workspace = single_workspace(service);
    let mut packages = workspace.packages().filter(|it| it.name() == name);
    match (packages.next(), packages.next()) {
        (Some(pkg), None) => pkg,
        _ => panic!("Package with name `{name}` does not exists"),
    }
}

/// `CargoProjectsService.enableCargoFeature(packageName, featureName)`.
pub fn enable_cargo_feature(service: &dyn CargoProjectsService, package_name: &str, feature: &str) {
    modify_cargo_feature(service, package_name, feature, FeatureState::Enabled);
}

/// `CargoProjectsService.disableCargoFeature(packageName, featureName)`.
pub fn disable_cargo_feature(
    service: &dyn CargoProjectsService,
    package_name: &str,
    feature: &str,
) {
    modify_cargo_feature(service, package_name, feature, FeatureState::Disabled);
}

fn modify_cargo_feature(
    service: &dyn CargoProjectsService,
    package_name: &str,
    feature: &str,
    state: FeatureState,
) {
    let project = single_project(service);
    let feature = PackageFeature::new(single_package(service, package_name), feature);
    service.modify_features(&project, &FxHashSet::from_iter([feature]), state);
}

/// `CargoWorkspace.Package.checkFeatureState`.
#[track_caller]
pub fn check_feature_state(pkg: &Package, feature_name: &FeatureName, expected: FeatureState) {
    let Some(&state) = pkg.feature_state().get(feature_name) else {
        panic!(
            "Feature `{feature_name}` does not exists in package `{}:{}`",
            pkg.name(),
            pkg.version()
        );
    };
    assert!(
        state == expected,
        "Feature `{feature_name}` in package `{}:{}` is expected to be {expected:?}, but it is {state:?}",
        pkg.name(),
        pkg.version()
    );
}

#[track_caller]
pub fn check_feature_enabled(pkg: &Package, feature_name: &FeatureName) {
    check_feature_state(pkg, feature_name, FeatureState::Enabled);
}

#[track_caller]
pub fn check_feature_disabled(pkg: &Package, feature_name: &FeatureName) {
    check_feature_state(pkg, feature_name, FeatureState::Disabled);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prepend_indent_matches_kotlin() {
        assert_eq!(prepend_indent("a\n\n  b", "/// "), "/// a\n/// \n///   b");
        assert_eq!(prepend_indent("a\n      ", "/// "), "/// a\n      ");
        assert_eq!(prepend_indent("", "/// "), "/// ");
    }

    #[test]
    fn trim_indent_matches_kotlin() {
        assert_eq!(trim_indent("\n    fn main() {}\n"), "fn main() {}");
        assert_eq!(
            trim_indent("\n        fn a() {\n            1\n        }\n    "),
            "fn a() {\n    1\n}"
        );
        assert_eq!(trim_indent("  a\n\n  b"), "a\n\nb");
        assert_eq!(trim_indent("    a\n  \n    b\n"), "a\n\nb");
        assert_eq!(trim_indent(""), "");
        assert_eq!(trim_indent("x"), "x");
        assert_eq!(trim_indent("\r\n  a\r\n    b\r\n"), "a\n  b");
    }

    #[test]
    fn trim_margin_matches_kotlin() {
        assert_eq!(trim_margin("\n    |a\n    |  b\n"), "a\n  b");
    }

    #[test]
    fn camel_to_snake() {
        assert_eq!(camel_or_words_to_snake("test foo bar"), "test_foo_bar");
        assert_eq!(camel_or_words_to_snake("testFooBar"), "test_foo_bar");
        assert_eq!(camel_or_words_to_snake("fn"), "fn");
    }

    #[test]
    fn pretty_json() {
        let value: serde_json::Value =
            serde_json::from_str(r#"{"a": 1, "b": [1, "x"], "c": {}, "d": {"e": []}}"#).unwrap();
        assert_eq!(
            to_test_pretty_json(&value),
            "{\n  \"a\": 1,\n  \"b\": [ 1, \"x\" ],\n  \"c\": { },\n  \"d\": {\n    \"e\": [ ]\n  }\n}"
        );
        let value: serde_json::Value =
            serde_json::from_str(r#"[[], [{}], {"z": 1, "a": 2}]"#).unwrap();
        assert_eq!(
            to_test_pretty_json(&value),
            "[ [ ], [ { } ], {\n  \"a\": 2,\n  \"z\": 1\n} ]"
        );
    }

    #[test]
    fn expect_panic_reports_message() {
        assert_eq!(expect_panic(|| panic!("boom")), "boom");
        let message = panic_message(
            panic::catch_unwind(|| expect_panic(|| {}))
                .unwrap_err()
                .as_ref(),
        );
        assert_eq!(message, "No panic was raised during the test");
    }
}
