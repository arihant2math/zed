//! Ported from intellij-rust: src/test/kotlin/org/rustPerformanceTests/RustCompilerErrorComparisonTest.kt
//!
//! Runs our inspections against the Rust compiler's test suite and reports detected false
//! negatives and false positives. A verbose report is written to `target/reports`. The test
//! assumes `https://github.com/rust-lang/rust.git` is cloned into the `rust` directory of the
//! real projects (see [`real_projects_dir`]).

use std::collections::BTreeMap;
use std::fmt;
use std::fmt::Write as _;
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::time::Duration;

use indexmap::IndexMap;
use rover_cargo::project::workspace::Edition;
use rover_core::lang_core::compiler_feature::{CompilerFeature, FeatureState};
use rover_core::psi::ext::{RsDocAndAttributeOwnerExt, RsMetaItemRsMetaItemPsiOrStubExt};
use rover_core::psi::rs_file::RsFile;
use rover_db::Change;
use rover_ide::framework::HighlightSeverity;
use rover_test_harness::fixture::{RsTestBase, TestFixture};
use rover_test_harness::json_runner::CorpusRunner;
use rover_test_harness::real_project::real_projects_dir;
use rover_test_harness::util::rover_root;
use serde::Serialize;

use super::logical_position;
use super::rs_real_project_analysis_test::set_up_inspections;
use crate::engine::highlight::highlight_infos;

const CLASS: &str = "RustCompilerErrorComparisonTest";

/// Highlighting the thousands of UI tests takes hours.
const TIMEOUT: Duration = Duration::from_secs(6 * 60 * 60);

pub fn register(runner: &mut CorpusRunner) {
    runner.register_timeout(CLASS, TIMEOUT);
    runner.register_skip_reason(CLASS, |_| {
        (!ui_tests_dir().is_dir()).then(|| {
            format!(
                "the Rust compiler is not cloned: git clone https://github.com/rust-lang/rust.git {}",
                real_projects_dir().join("rust").display()
            )
        })
    });
    // `@ProjectDescriptor(WithStdlibRustProjectDescriptor::class)`,
    // `@MockRustcVersion("1.70.0-nightly")`
    runner.register_method(CLASS, "test", |ctx| {
        test(&ctx.base());
        Ok(())
    });
}

/// The UI tests of the Rust compiler, `testData/rust/tests/ui`.
fn ui_tests_dir() -> PathBuf {
    real_projects_dir().join("rust/tests/ui")
}

fn test(base: &RsTestBase) {
    base.run(|f| {
        let root = ui_tests_dir();
        if !root.is_dir() {
            panic!(
                "Please run `git clone https://github.com/rust-lang/rust.git {}`",
                real_projects_dir().join("rust").display()
            );
        }

        let result = analyze_files_in(f, &root);

        let overall_stats = result
            .values()
            .fold(Stats::default(), |a, l| a + l.stats);

        write_markdown_and_html_report(overall_stats, &result);
        write_json_report(&result);
        write_csv_report(&result);

        if std::env::var_os("TEAMCITY_VERSION").is_some() {
            let statistic = |key: &str, value: usize| {
                println!(
                    "##teamcity[buildStatisticValue key='org.rust.compiler.test.{key}' value='{value}']"
                );
            };
            statistic("all", overall_stats.all);
            statistic("full", overall_stats.full);
            statistic("partial", overall_stats.partial);
            statistic("false-negatives", overall_stats.false_negatives);
            statistic("false-positives", overall_stats.false_positives);
            for path in [
                report_path("md"),
                report_path("html"),
                report_path("json"),
                report_path("csv"),
            ] {
                println!("##teamcity[publishArtifacts '{}']", path.display());
            }
        }
    });
}

/// The path of the report with the extension `extension`.
fn report_path(extension: &str) -> PathBuf {
    rover_root().join(format!(
        "target/reports/rust-compiler-error-comparison-test-report.{extension}"
    ))
}

#[track_caller]
fn write_report(extension: &str, text: &str) {
    let path = report_path(extension);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .unwrap_or_else(|error| panic!("cannot create {}: {error}", parent.display()));
    }
    std::fs::write(&path, text)
        .unwrap_or_else(|error| panic!("cannot write {}: {error}", path.display()));
}

fn write_markdown_and_html_report(
    overall_stats: Stats,
    result: &IndexMap<String, ErrorMismatches>,
) {
    let markdown_string = generate_markdown_string(overall_stats, result);
    write_report("md", &markdown_string);

    let html_string = markdown_to_html(&markdown_string);
    let mut output = String::new();
    output.push_str("<html>\n");
    output.push_str(
        r#"<head>
    <meta charset="utf-8">
    <style>
        body {
            font-family: system-ui, -apple-system, Segoe UI, Roboto, Noto Sans, Ubuntu,
                         Cantarell, Helvetica Neue, Arial, sans-serif;
        }
        h1 {
            font-size: 1.5em;
        }
        h2 {
            font-size: 1.2em;
        }
        @media (prefers-color-scheme: dark) {
            body {
                color: rgb(187, 187, 187);
                background-color: rgb(35, 39, 43);
            }
        }
    </style>
</head>
"#,
    );
    output.push_str(&html_string);
    output.push('\n');
    output.push_str("</html>\n");
    write_report("html", &output);
}

fn generate_markdown_string(
    overall_stats: Stats,
    result: &IndexMap<String, ErrorMismatches>,
) -> String {
    let mut output = String::new();
    let s = overall_stats;
    output.push_str("# Overall stats:\n");
    let _ = writeln!(output, "* ✅ full match - {}/{}", s.full, s.all);
    let _ = writeln!(output, "* ⚠️ partial match - {}/{}", s.partial, s.all);
    let _ = writeln!(
        output,
        "* ❌ false negative - {}/{}",
        s.false_negatives, s.all
    );
    let _ = writeln!(
        output,
        "* ☠️ false positive - {}/{}",
        s.false_positives, s.all
    );
    output.push('\n');
    for (heading, mismatches) in result {
        let s = mismatches.stats;
        let _ = writeln!(
            output,
            "## {heading} (✅ - {}/{all}, ⚠️ - {}/{all}, ❌ - {}/{all}, ☠️ - {}/{all})",
            s.full,
            s.partial,
            s.false_negatives,
            s.false_positives,
            all = s.all
        );
        for e in &mismatches.mismatches {
            let _ = writeln!(
                output,
                "* {} {}:{} - {}",
                e.status.emoji(),
                e.file,
                e.line_number,
                e.message
            );
        }
        output.push('\n');
    }
    output
}

/// The HTML of the report Markdown, which consists of headers and bullet lists only.
fn markdown_to_html(markdown: &str) -> String {
    let mut html = String::from("<body>");
    let mut in_list = false;
    for line in markdown.lines() {
        let item = line.strip_prefix("* ");
        if in_list && item.is_none() {
            html.push_str("</ul>");
            in_list = false;
        }
        if let Some(item) = item {
            if !in_list {
                html.push_str("<ul>");
                in_list = true;
            }
            let _ = write!(html, "<li>{}</li>", escape_html(item));
        } else if let Some(heading) = line.strip_prefix("## ") {
            let _ = write!(html, "<h2>{}</h2>", escape_html(heading));
        } else if let Some(heading) = line.strip_prefix("# ") {
            let _ = write!(html, "<h1>{}</h1>", escape_html(heading));
        } else if !line.trim().is_empty() {
            let _ = write!(html, "<p>{}</p>", escape_html(line));
        }
    }
    if in_list {
        html.push_str("</ul>");
    }
    html.push_str("</body>");
    html
}

fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn write_json_report(result: &IndexMap<String, ErrorMismatches>) {
    let json = serde_json::to_string_pretty(result).expect("invariant: the report serializes");
    write_report("json", &json);
}

fn write_csv_report(result: &IndexMap<String, ErrorMismatches>) {
    let mut output = String::from("error,full,partial,false_negative,false_positive\n");
    for (heading, mismatches) in result {
        let s = mismatches.stats;
        let _ = writeln!(
            output,
            "{},{},{},{},{}",
            heading.replace(',', "-"),
            s.full,
            s.partial,
            s.false_negatives,
            s.false_positives
        );
    }
    write_report("csv", &output);
}

fn analyze_files_in(f: &mut TestFixture, root: &Path) -> IndexMap<String, ErrorMismatches> {
    let mut files: Vec<PathBuf> = walkdir::WalkDir::new(root)
        .sort_by_file_name()
        .into_iter()
        .filter_map(Result::ok)
        .filter(|it| it.file_type().is_file())
        .map(walkdir::DirEntry::into_path)
        .filter(|it| it.to_string_lossy().ends_with(".rs"))
        .collect();
    files.retain(|file| {
        let path = file.to_string_lossy().replace('\\', "/");
        !EXCLUDED_FILES.iter().any(|it| path.ends_with(it))
            && !EXCLUDED_PATHS.iter().any(|it| path.contains(it))
    });

    let mut results: BTreeMap<ErrorHeading, Vec<ErrorMismatch>> = BTreeMap::new();

    for (i, file) in files.iter().enumerate() {
        println!("Analyzing ({i}/{}) {}", files.len(), file.display());
        analyze_file(f, file, &mut results, root);
    }
    for list in results.values_mut() {
        list.sort_by(|a, b| (&a.file, a.line_number).cmp(&(&b.file, b.line_number)));
    }
    results
        .into_iter()
        .filter_map(|(heading, mismatches)| {
            let stats = Stats::of(&mismatches);
            // Filter out false positives from our own errors that does not correspond to any
            // Rustc error
            let should_ignore = matches!(heading, ErrorHeading::WithoutErrorCode(_))
                && stats.full == 0
                && stats.partial == 0
                && stats.false_negatives == 0;
            if should_ignore {
                return None;
            }
            Some((heading.to_string(), ErrorMismatches { stats, mismatches }))
        })
        .collect()
}

fn analyze_file(
    f: &mut TestFixture,
    file: &Path,
    results: &mut BTreeMap<ErrorHeading, Vec<ErrorMismatch>>,
    root: &Path,
) {
    let Some(file_name) = file.file_name().map(|it| it.to_string_lossy()) else {
        return;
    };
    let stderr_file = file.with_file_name(file_name.replace(".rs", ".stderr"));
    let Ok(stderr) = std::fs::read_to_string(&stderr_file) else {
        return;
    };
    let expected_errors = parse_stderr_file(&stderr);
    if expected_errors.is_empty() {
        return;
    }

    let Ok(code) = std::fs::read_to_string(file) else {
        return;
    };
    let mut edition = Edition::Edition2015;
    for (cfg, line) in iter_header(&code) {
        if cfg.is_some() {
            return;
        }
        if line.starts_with("revision:")
            || line.starts_with("aux-build:")
            || line.starts_with("aux-crate:")
        {
            return;
        }
        if let Some(value) = line.strip_prefix("edition:") {
            edition = match value.trim_start() {
                "2015" => Edition::Edition2015,
                "2018" => Edition::Edition2018,
                "2021" => Edition::Edition2021,
                "2024" => Edition::Edition2024,
                _ => return,
            };
        }
    }
    let _edition = f.cargo_projects().set_edition(edition);

    let file_id = f.inline_main(&code);
    let db = f.db().clone();
    let Some(psi_file) = RsFile::from_file_id(&db, file_id) else {
        return;
    };
    if has_unstable_features(&db, &psi_file)
        || psi_file
            .psi_node()
            .query_attributes(&db)
            .has_attribute(&db, "deny")
    {
        return;
    }

    let request = set_up_inspections();
    let highlight_infos =
        match panic::catch_unwind(AssertUnwindSafe(|| highlight_infos(&db, file_id, &request))) {
            Ok(Ok(infos)) => infos,
            Ok(Err(error)) => {
                eprintln!("{error}");
                println!("Error analyzing {}", file.display());
                return;
            }
            Err(payload) => {
                eprintln!(
                    "{}",
                    rover_test_harness::util::panic_message(payload.as_ref())
                );
                println!("Error analyzing {}", file.display());
                return;
            }
        };
    let text = f.file_text();
    let mut actual_errors = Vec::new();
    for highlight_info in highlight_infos {
        let annotation = highlight_info.annotation;
        if annotation.severity < HighlightSeverity::Error {
            continue;
        }
        let (line, _) = logical_position(&text, annotation.range.start());
        let message = annotation.message.unwrap_or_default();
        let error_code = find_error_code(&message).map(str::to_owned);
        actual_errors.push(PluginErrorSpecification {
            error_code,
            message,
            line_number: line + 1,
        });
    }
    let path = f.file_path();
    let mut change = Change::new();
    change.set_file_text(path, "");
    db.apply_change(change)
        .unwrap_or_else(|error| panic!("cannot clear the file: {error}"));
    let file_path = file
        .to_string_lossy()
        .strip_prefix(&*root.to_string_lossy())
        .map(str::to_owned)
        .unwrap_or_else(|| file.to_string_lossy().into_owned());
    collect_error_mismatches(&expected_errors, actual_errors, results, &file_path);
}

fn collect_error_mismatches(
    expected_errors: &[RustcErrorSpecification],
    mut actual_errors: Vec<PluginErrorSpecification>,
    results: &mut BTreeMap<ErrorHeading, Vec<ErrorMismatch>>,
    file_path: &str,
) {
    for expected_error in expected_errors {
        if !collect_error_mismatch(true, expected_error, &mut actual_errors, results, file_path) {
            collect_error_mismatch(
                false,
                expected_error,
                &mut actual_errors,
                results,
                file_path,
            );
        }
    }
    // All matched error has been removed from `actual_errors`, the rest errors are false
    // positive
    for false_positive_error in actual_errors {
        results
            .entry(false_positive_error.error_heading())
            .or_default()
            .push(ErrorMismatch {
                status: ErrorStatus::FalsePositive,
                file: file_path.to_owned(),
                line_number: false_positive_error.line_number,
                message: false_positive_error.message,
            });
    }
}

fn collect_error_mismatch(
    match_exactly: bool,
    expected_error: &RustcErrorSpecification,
    actual_errors: &mut Vec<PluginErrorSpecification>,
    results: &mut BTreeMap<ErrorHeading, Vec<ErrorMismatch>>,
    file_path: &str,
) -> bool {
    let line_number = expected_error.line_number;
    let corresponding_index = if match_exactly {
        let Some(index) = actual_errors.iter().position(|it| {
            it.line_number == line_number && it.error_code == expected_error.error_code
        }) else {
            return false;
        };
        Some(index)
    } else {
        actual_errors
            .iter()
            .position(|it| it.line_number == line_number)
    };
    let corresponding_actual_error = corresponding_index.map(|it| actual_errors.remove(it));
    let status = match corresponding_actual_error {
        None => ErrorStatus::FalseNegative,
        Some(actual) if actual.error_code == expected_error.error_code => ErrorStatus::Full,
        Some(_) => ErrorStatus::Partial,
    };
    results
        .entry(expected_error.error_heading())
        .or_default()
        .push(ErrorMismatch {
            status,
            file: file_path.to_owned(),
            line_number,
            message: expected_error.message.clone(),
        });
    true
}

/// Whether the file enables a feature that is not stable.
fn has_unstable_features(db: &rover_db::RoverDb, file: &RsFile) -> bool {
    file.psi_node()
        .query_attributes(db)
        .attrs_by_name(db, "feature")
        .iter()
        .any(|it| {
            let Some(args) = it.meta_item_args(db) else {
                return false;
            };
            let list = args.meta_item_list(db);
            let [single] = list.as_slice() else {
                return false;
            };
            let Some(name) = single.name(db) else {
                return false;
            };
            let Some(feature) = CompilerFeature::find(&name) else {
                return false;
            };
            feature.state != FeatureState::Accepted
        })
}

/// The header comments of a test: `//[cfg] line` and `// line` before the first `fn` or `mod`.
fn iter_header(text: &str) -> impl Iterator<Item = (Option<&str>, &str)> {
    text.lines()
        .map(str::trim)
        .take_while(|it| !it.starts_with("fn") && !it.starts_with("mod"))
        .filter_map(|line| {
            let content = line.strip_prefix("//")?.trim_start();
            Some(match content.find(']') {
                None => (None, content),
                Some(close_bracket) => (
                    Some(content.get(1..close_bracket).unwrap_or_default()),
                    content[close_bracket + 1..].trim_start(),
                ),
            })
        })
}

fn parse_stderr_file(text: &str) -> Vec<RustcErrorSpecification> {
    let mut errors = Vec::new();
    let mut iter = text.lines();
    while let Some(line) = iter.next() {
        let mut error_code = None;
        let message = if let Some(rest) = line.strip_prefix("error[") {
            let Some(close) = rest.find(']') else {
                continue;
            };
            error_code = Some(rest[..close].to_owned());
            &line[line.find(':').map_or(line.len(), |it| it + 1)..]
        } else if let Some(rest) = line.strip_prefix("error:") {
            if line.ends_with("(error E0445)") {
                error_code = Some("E0445".to_owned());
            }
            if line.ends_with("(error E0446)") {
                error_code = Some("E0446".to_owned());
            }
            rest
        } else {
            continue;
        }
        .trim()
        .to_owned();
        let Some(loc_line) = iter.next().map(str::trim) else {
            continue;
        };
        if !loc_line.starts_with("-->") {
            continue;
        }
        let parts: Vec<&str> = loc_line.split(':').collect();
        if parts.len() < 2 {
            continue;
        }
        if let Ok(line_number) = parts[parts.len() - 2].parse::<usize>() {
            errors.push(RustcErrorSpecification {
                error_code,
                message,
                line_number,
            });
        }
    }
    errors
}

/// The first match of `E([0-9]{4})`.
fn find_error_code(message: &str) -> Option<&str> {
    let bytes = message.as_bytes();
    (0..bytes.len().saturating_sub(4)).find_map(|start| {
        let candidate = bytes.get(start..start + 5)?;
        (candidate[0] == b'E' && candidate[1..].iter().all(u8::is_ascii_digit))
            .then(|| &message[start..start + 5])
    })
}

/// A rustc error of a `.stderr` file.
struct RustcErrorSpecification {
    /// E0000 (with `E` letter)
    error_code: Option<String>,
    message: String,
    /// 1-based
    line_number: usize,
}

impl RustcErrorSpecification {
    fn error_heading(&self) -> ErrorHeading {
        match &self.error_code {
            Some(error_code) => ErrorHeading::WithErrorCode(error_code.clone()),
            None => ErrorHeading::WithoutErrorCode(extract_message_heading(&self.message)),
        }
    }
}

/// An error highlighted by the plugin.
struct PluginErrorSpecification {
    /// E0000 (with `E` letter)
    error_code: Option<String>,
    message: String,
    /// 1-based
    line_number: usize,
}

impl PluginErrorSpecification {
    fn error_heading(&self) -> ErrorHeading {
        match &self.error_code {
            Some(error_code) => ErrorHeading::WithErrorCode(error_code.clone()),
            None => ErrorHeading::WithoutErrorCode(self.message.clone()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
struct ErrorMismatch {
    status: ErrorStatus,
    file: String,
    /// 1-based
    line_number: usize,
    message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct ErrorMismatches {
    stats: Stats,
    mismatches: Vec<ErrorMismatch>,
}

/// Errors with a code come first, by code, then the others by heading.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum ErrorHeading {
    WithErrorCode(String),
    WithoutErrorCode(String),
}

impl fmt::Display for ErrorHeading {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ErrorHeading::WithErrorCode(error_code) => f.write_str(error_code),
            ErrorHeading::WithoutErrorCode(heading) => f.write_str(heading),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
enum ErrorStatus {
    Full,
    Partial,
    FalseNegative,
    FalsePositive,
}

impl ErrorStatus {
    fn emoji(self) -> &'static str {
        match self {
            ErrorStatus::Full => "✅",
            ErrorStatus::Partial => "⚠️",
            ErrorStatus::FalseNegative => "❌",
            ErrorStatus::FalsePositive => "☠️",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
struct Stats {
    all: usize,
    full: usize,
    partial: usize,
    false_negatives: usize,
    false_positives: usize,
}

impl std::ops::Add for Stats {
    type Output = Stats;

    fn add(self, other: Stats) -> Stats {
        Stats {
            all: self.all + other.all,
            full: self.full + other.full,
            partial: self.partial + other.partial,
            false_negatives: self.false_negatives + other.false_negatives,
            false_positives: self.false_positives + other.false_positives,
        }
    }
}

impl Stats {
    fn of(errors: &[ErrorMismatch]) -> Stats {
        let count = |status: ErrorStatus| errors.iter().filter(|it| it.status == status).count();
        Stats {
            all: errors.len(),
            full: count(ErrorStatus::Full),
            partial: count(ErrorStatus::Partial),
            false_negatives: count(ErrorStatus::FalseNegative),
            false_positives: count(ErrorStatus::FalsePositive),
        }
    }
}

const EXCLUDED_FILES: &[&str] = &[
    "/diagnostic-flags/terminal_urls.rs",
    "/nll/user-annotations/normalization-infer.rs",
    "/consts/issue-103790.rs",
    "/macros/issue-16098.rs",
    "/macros/trace_faulty_macros.rs",
    "/traits/issue-33140.rs",
    "/traits/mutual-recursion-issue-75860.rs",
    "/imports/issue-30560.rs",
    "/const-generics/occurs-check/unify-n-nplusone.rs",
    "/associated-types/impl-wf-cycle-1.rs",
    "/associated-types/impl-wf-cycle-2.rs",
    "/traits/new-solver/exponential-trait-goals.rs",
];

const EXCLUDED_PATHS: &[&str] = &["/dep-graph/", "/asm/"];

const PARSER_MESSAGES: &[&str] = &[
    "identifier contains uncommon Unicode codepoints",
    "this file contains an unclosed delimiter",
    "return types are denoted using `->`",
    "comparison operators cannot be chained",
    "denote infinite loops with `loop { ... }`",
    "struct fields are separated by `,`",
    "Ferris cannot be used as an identifier",
    "macro names aren't followed by a `!`",
    "structs are not allowed in struct definitions",
    "parenthesized lifetime bounds are not supported",
    "`mut` must be followed by a named binding",
    "unmatched angle bracket",
    "generic parameters without surrounding angle brackets",
    "suffixes on byte string literals are invalid",
    "overlong unicode escape",
    "at least one trait must be specified",
    "missing type to the right of `=`",
    "missing angle brackets in associated item path",
    "missing `fn` for method definition",
    "`~` cannot be used as a unary operator",
    "this is a block expression, not an array",
    "closure bodies that contain statements must be surrounded by braces",
    "expected string literal",
    "free function without a body",
    "missing `in` in `for` loop",
    "unexpected keyword `Self` in generic parameters",
    "block label not supported here",
    "malformed loop label",
    "unexpected parentheses surrounding `for` loop head",
    "missing fragment specifier",
    "unexpected token `||` in pattern",
    "unexpected `||` before function parameter",
    "expected item after attributes",
    "expected statement after outer attribute",
    "an inner attribute is not permitted in this context",
    "an inner attribute is not permitted following an outer attribute",
    "attribute without generic parameters",
    "character constant must be escaped",
    "missing condition for `if` expression",
    "struct literal body without path",
    "non-item in item list",
    "encountered diff marker",
    "expected item after doc comment",
    "suffixes on a tuple index are invalid",
    "Rust has no postfix increment operator",
    "Rust has no prefix increment operator",
    "an inner attribute is not permitted following an outer doc comment",
    "pattern on wrong side of `@`",
    "left-hand side of `@` must be a binding",
    "unexpected `if` in the condition expression",
    "you might have meant to write `impl` instead of `fn`",
    "invalid `struct` delimiters or `fn` call arguments",
    "unmatched angle brackets",
    "missing trait in a trait impl",
    "missing `fn` or `struct` for function or struct definition",
    "missing `fn` for function definition",
    "lifetime must precede `mut`",
    "invalid `?` in type",
    "expected pattern, found keyword `in`",
    "labeled expression must be followed by `:`",
    "parentheses are required around this expression to avoid confusion with a labeled break expression",
    "`match` arm body without braces",
    "invalid struct literal",
    "missing expression to iterate on in `for` loop",
    "`mut` must be attached to each individual binding",
    "`mut` on a binding may not be repeated",
    "lifetimes cannot start with a number",
    "found single colon before projection in qualified path",
    "too many `#` when terminating raw string",
    "union fields are separated by `,`",
    "`mut` must precede `dyn`",
    "default values on `struct` fields aren't supported",
    "invalid `dyn` keyword",
    "field expressions cannot have generic arguments",
    "function body cannot be `= expression;`",
    "cannot define duplicate `where` clauses on an item",
];

const LITERAL_MESSAGES: &[&str] = &[
    "non-ASCII character in byte string literal",
    "expected at least one digit in exponent",
    "suffixes on string literals are invalid",
    "incorrect unicode escape sequence",
    "character literal may only contain one codepoint",
    "binary float literal is not supported",
    "integer literal is too large",
    "numeric character escape is too short",
    "empty character literal",
    "empty unicode escape",
    "octal float literal is not supported",
    "hexadecimal float literal is not supported",
    "invalid base prefix for number literal",
    "out of range hex escape",
    "suffixes on char literals are invalid",
    "suffixes on byte literals are invalid",
    "non-ASCII character in byte literal",
    "non-ASCII character in raw byte string literal",
    "unicode escape in byte string",
    "invalid start of unicode escape: `_`",
    "float literals must have an integer part",
    "invalid trailing slash in literal",
    "invalid unicode character escape",
    "unterminated unicode escape",
    "underscore literal suffix is not allowed",
];

fn extract_message_heading(m: &str) -> String {
    let heading = match m {
        _ if m.starts_with('[') && m.ends_with(']') => "no message",
        _ if PARSER_MESSAGES.contains(&m) => "Parser",

        "allocators must be statics" => "Allocator",
        "cannot define multiple global allocators" => "Allocator",

        _ if LITERAL_MESSAGES.contains(&m) => "Literal",

        "repetition matches empty token tree" => "Declarative macro",
        "expected a statement" => "Declarative macro",
        "this must repeat at least once" => "Declarative macro",
        "meta-variable repeats with different Kleene operator" => "Declarative macro",

        _ if m.starts_with("unexpected token:") => "Parser",
        _ if m.starts_with("unknown start of token:") => "Parser",
        _ if m.starts_with("expected identifier, found ") => "Parser",
        _ if m.starts_with("expected expression, found ") => "Parser",
        _ if m.starts_with("expected one of") => "Parser",
        _ if m.starts_with("found invalid character;") => "Parser",
        _ if m.starts_with("expected type, found ") => "Parser",
        _ if m.starts_with("identifiers cannot contain emoji:") => "Parser",
        _ if m.starts_with("expected associated constant bound, found ") => "Parser",
        _ if m.starts_with("expected item, found ") => "Parser",
        _ if m.starts_with("bare CR not allowed in ") => "Parser",
        _ if m.starts_with("expected pattern, found ") => "Parser",
        _ if m.ends_with(" is not followed by an item") => "Parser",
        _ if m.ends_with(" is not a logical operator") => "Parser",

        _ if m.starts_with("invalid format string:") => "format string",
        _ if m.starts_with("duplicate argument named ") => "format string",
        _ if m.starts_with("invalid reference to positional arguments ") => "format string",
        _ if m.starts_with("unknown format trait ") => "format string",
        _ if m.contains("positional arguments in format string") => "format string",
        _ if m.contains("positional argument in format string") => "format string",
        _ if m.contains("invalid reference to positional argument") => "format string",
        "multiple unused formatting arguments" => "format string",
        "positional arguments cannot follow named arguments" => "format string",
        "format argument must be a string literal" => "format string",

        _ if m.starts_with("unreachable ") => "unreachable",
        _ if m.starts_with("use of deprecated ") => "use of deprecated",
        _ if m.contains("that will be deprecated in") => "use of deprecated",
        _ if m.starts_with("evaluate(") => "evaluate()",
        _ if m.starts_with("unnecessary ") => "unnecessary",
        _ if m.starts_with("braces around ") && m.ends_with("is unnecessary") => "unnecessary",
        _ if m.starts_with("missing documentation for ") => "missing documentation",
        _ if m.starts_with("no rules expected the token") => "Declarative macro",
        _ if m.starts_with("unexpected end of macro invocation") => "Declarative macro",
        _ if m.starts_with("macro expansion ignores token") => "Declarative macro",
        _ if m.starts_with("invalid macro matcher;") => "Declarative macro",
        _ if m.starts_with("invalid reference to positional argument ") => {
            "invalid reference to positional argument"
        }
        _ if m.starts_with("function pointer calls are not allowed in ") => {
            "function pointer calls are not allowed in"
        }
        _ if m.starts_with("`..` can only be used once per") => "`..` can only be used once",
        _ if m.ends_with(" is private") => "%X is private",
        _ if m.ends_with(" without body") => "%X without body",
        _ if m.ends_with(" cannot be `default`") => "`default`",
        "a static item cannot be `default`" => "`default`",
        _ if m.ends_with(" never used") => "never used",
        _ if m.ends_with(" is not supported in `extern` blocks") => {
            "is not supported in `extern` blocks"
        }
        _ if m.ends_with(" that must be used") => "must use",
        _ if m.ends_with(" never read") => "never read",
        _ if m.ends_with(" is still repeating at this depth") => "Declarative macro",
        _ if m.ends_with(" never constructed") => "%X is never constructed",
        _ if m.ends_with(" is not supported in `trait`s or `impl`s") => {
            "%X is not supported in `trait`s or `impl`s"
        }
        _ if m.ends_with(" cannot be declared unsafe") => "cannot be declared unsafe",
        _ if m.contains("should have") && m.ends_with(" name") => "Naming",
        _ if m.starts_with("cannot find ") && m.ends_with(" in this scope") => {
            "Cannot find %X in this scope"
        }
        _ if m.contains(" is not allowed in ") => "%X is not allowed in %Y",
        _ => {
            let replaced = replace_variables(m);
            let heading = match replaced.as_str() {
                "leading %X is not supported"
                | "unexpected %X"
                | "expected parameter name, found %X"
                | "unexpected %X in pattern"
                | "found associated const %X when type was expected"
                | "missing type for %X item"
                | "unexpected %X after identifier"
                | "unexpected keyword %X after identifier"
                | "%X is interpreted as a start of generic arguments for %X, not a comparison"
                | "%X is interpreted as a start of generic arguments for %X, not a shift"
                | "mismatched closing delimiter: %X"
                | "invalid comparison operator %X"
                | "unexpected closing delimiter: %X"
                | "keyword %X is written in a wrong case" => "Parser",
                it if it.starts_with("expected %X") => "Parser",
                "expected unsuffixed literal or identifier, found %X"
                | "invalid width %X for float literal"
                | "invalid digit for a base %X literal"
                | "unknown character escape: %X"
                | "values of the type %X are too big for the current architecture"
                | "invalid suffix %X for number literal"
                | "invalid suffix %X for float literal"
                | "unknown byte escape: %X"
                | "invalid character in numeric character escape: %X"
                | "byte constant must be escaped: %X" => "Literal",
                it if it.ends_with("character isn't allowed in %X") => {
                    "character isn't allowed in %X"
                }
                _ => return replaced,
            };
            return heading.to_owned();
        }
    };
    heading.to_owned()
}

/// Replaces the matches of ``([0-9]+)|`([^`]*)`(, `([^`]*)`)*`` with `%X`.
fn replace_variables(message: &str) -> String {
    /// The length of a `` `...` `` quote at the start of `text`.
    fn quote_len(text: &str) -> Option<usize> {
        let rest = text.strip_prefix('`')?;
        Some(rest.find('`')? + 2)
    }

    let mut result = String::with_capacity(message.len());
    let mut rest = message;
    while let Some(c) = rest.chars().next() {
        if c.is_ascii_digit() {
            let len = rest
                .find(|it: char| !it.is_ascii_digit())
                .unwrap_or(rest.len());
            result.push_str("%X");
            rest = &rest[len..];
        } else if let Some(mut len) = quote_len(rest) {
            while let Some(next) = rest[len..].strip_prefix(", ").and_then(quote_len) {
                len += 2 + next;
            }
            result.push_str("%X");
            rest = &rest[len..];
        } else {
            result.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stderr_files() {
        let errors = parse_stderr_file(
            "error[E0308]: mismatched types\n  --> $DIR/foo.rs:3:5\n   |\n\
             error: unexpected token: `;`\n  --> $DIR/foo.rs:7:1\n\
             warning: unused\n  --> $DIR/foo.rs:9:1\n",
        );
        let summary: Vec<_> = errors
            .iter()
            .map(|it| {
                (
                    it.error_code.as_deref(),
                    it.message.as_str(),
                    it.line_number,
                )
            })
            .collect();
        assert_eq!(
            summary,
            [
                (Some("E0308"), "mismatched types", 3),
                (None, "unexpected token: `;`", 7)
            ]
        );
    }

    #[test]
    fn headers() {
        let header: Vec<_> =
            iter_header("// edition:2018\n//[rev] check-pass\nuse a;\nfn main() {}\n// x")
                .collect();
        assert_eq!(
            header,
            [(None, "edition:2018"), (Some("rev"), "check-pass")]
        );
    }

    #[test]
    fn message_headings() {
        assert_eq!(extract_message_heading("[E0308]"), "no message");
        assert_eq!(extract_message_heading("unexpected token: `;`"), "Parser");
        assert_eq!(extract_message_heading("unexpected `x`"), "Parser");
        assert_eq!(
            extract_message_heading("field `a`, `b` of struct is too big: 42"),
            "field %X of struct is too big: %X"
        );
        assert_eq!(
            extract_message_heading("unknown byte escape: `q`"),
            "Literal"
        );
    }

    #[test]
    fn error_codes() {
        assert_eq!(find_error_code("mismatched types [E0308]"), Some("E0308"));
        assert_eq!(find_error_code("E030"), None);
        assert_eq!(find_error_code("E0308"), Some("E0308"));
    }

    #[test]
    fn report_html() {
        let html = markdown_to_html("# Overall stats:\n* a <b>\n\n## E0308\n* c\n");
        assert_eq!(
            html,
            "<body><h1>Overall stats:</h1><ul><li>a &lt;b&gt;</li></ul><h2>E0308</h2><ul><li>c</li></ul></body>"
        );
    }
}
