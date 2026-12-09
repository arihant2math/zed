//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/annotator/RsExternalLinterUtils.kt

use std::sync::{Arc, LazyLock};

use camino::{Utf8Path, Utf8PathBuf};
use regex::Regex;
use rover_base::cancel::CancellationToken;
use rover_base::text::{LineIndex, TextRange};
use rover_cargo::toolchain::impl_::rustc_message::{Applicability, CargoTopMessage, RustcMessage};
use rover_cargo::toolchain::rs_toolchain_base::RsToolchainBase;
use rover_cargo::toolchain::tools::cargo::CargoCheckArgs;
use rover_core::psi::rs_file::RsFile;
use rover_db::{Deps, ProjectCache, RoverDb};
use serde_json::Value;

use crate::fixes::ApplySuggestionFix;
use crate::framework::annotator::{Annotation, HighlightSeverity, ProblemHighlightType};
use crate::inspections::lints::RsLint;

/// The lazily computed result of an external linter run: forcing it runs the linter, out of
/// any database snapshot.
pub type RsExternalLinterLazyResult = Arc<
    LazyLock<
        Option<RsExternalLinterResult>,
        Box<dyn FnOnce() -> Option<RsExternalLinterResult> + Send>,
    >,
>;

#[derive(Debug, Clone, Copy, Default)]
pub struct RsExternalLinterUtils;

impl RsExternalLinterUtils {
    /// The description of external linter annotations in unit tests, where real messages are
    /// out of our control.
    pub const TEST_MESSAGE: &'static str = "RsExternalLint";

    /// Returns (and caches if absent) the lazily computed messages of the external linter. The
    /// cache is dropped on any PSI change; the result is computed out of any snapshot, so it may
    /// already be outdated: check that the PSI did not change before applying it.
    pub fn check_lazily(
        db: &RoverDb,
        toolchain: Arc<dyn RsToolchainBase>,
        owner: CancellationToken,
        working_directory: &Utf8Path,
        args: CargoCheckArgs,
    ) -> RsExternalLinterLazyResult {
        todo!()
    }
}

/// The key of [`EXTERNAL_LINTER_LAZY_RESULT_CACHE`]: the linter results are Cargo
/// workspace-global, while the annotations are computed per file.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct LinterCacheKey {
    toolchain_location: Utf8PathBuf,
    working_directory: Utf8PathBuf,
    args: CargoCheckArgs,
}

static EXTERNAL_LINTER_LAZY_RESULT_CACHE: LazyLock<
    ProjectCache<LinterCacheKey, RsExternalLinterLazyResult>,
> = LazyLock::new(|| ProjectCache::with_dependency("externalLinterLazyResultCache", Deps::PSI_ANY));

/// A token cancelled by the next change of a physical file.
pub fn create_disposable_on_any_psi_change(db: &RoverDb) -> CancellationToken {
    todo!()
}

pub trait RsExternalLinterUtilsExt {
    /// Adds the annotations of the external linter messages about `file`, a file of a workspace
    /// package, with the quick fix of a message if it is at least as applicable as
    /// `min_applicability`.
    fn add_highlights_for_file(
        &mut self,
        db: &RoverDb,
        file: &RsFile,
        annotation_result: &RsExternalLinterResult,
        min_applicability: Applicability,
    );
}

impl RsExternalLinterUtilsExt for Vec<Annotation> {
    fn add_highlights_for_file(
        &mut self,
        db: &RoverDb,
        file: &RsFile,
        annotation_result: &RsExternalLinterResult,
        min_applicability: Applicability,
    ) {
        todo!()
    }
}

fn convert_severity(severity: HighlightSeverity) -> ProblemHighlightType {
    match severity {
        HighlightSeverity::Error => ProblemHighlightType::Error,
        HighlightSeverity::Warning => ProblemHighlightType::Warning,
        HighlightSeverity::WeakWarning => ProblemHighlightType::WeakWarning,
        HighlightSeverity::Information | HighlightSeverity::TextAttributes => {
            ProblemHighlightType::Information
        }
    }
}

const RUST_EXTERNAL_LINTER_ID: &str = "RsExternalLinterOptions";

/// The compiler messages of an external linter run, with the duration of the run in
/// milliseconds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RsExternalLinterResult {
    pub messages: Vec<CargoTopMessage>,
    pub execution_time: u64,
}

impl RsExternalLinterResult {
    pub fn new(command_output: &[String], execution_time: u64) -> RsExternalLinterResult {
        let messages = command_output
            .iter()
            .filter(|line| MESSAGE_REGEX.is_match(line))
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .filter(Value::is_object)
            .filter_map(|json| CargoTopMessage::from_json(&json))
            .collect();
        RsExternalLinterResult {
            messages,
            execution_time,
        }
    }
}

static MESSAGE_REGEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"^\s*\{.*"message".*$"#).expect("valid regex"));

/// A compiler message about the annotated file, ready to be shown.
#[derive(Debug)]
struct RsExternalLinterFilteredMessage {
    severity: HighlightSeverity,
    text_range: TextRange,
    message: String,
    html_tooltip: String,
    lint: Option<RsLint>,
    quick_fixes: Vec<ApplySuggestionFix>,
}

impl RsExternalLinterFilteredMessage {
    /// The message if it is about `file` and worth showing: global messages, the final
    /// "aborting due to" summaries and syntax errors are skipped.
    fn filter_message(
        db: &RoverDb,
        file: &RsFile,
        line_index: &LineIndex,
        message: &RustcMessage,
    ) -> Option<RsExternalLinterFilteredMessage> {
        todo!()
    }
}

static ERROR_REGEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^E\d{4}$").expect("valid regex"));

/// IntelliJ's `URLUtil.URL_PATTERN` without its look-behind, which excludes `www.` preceded by
/// a letter, a digit, `_` or `.`; check that condition at the match start.
static URL_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"\b(mailto:|(news|(ht|f)tp(s?))://|(www\.))[-A-Za-z0-9+$&@#/%?=~_|!:,.;]*[-A-Za-z0-9+$&@#/%=~_|]",
    )
    .expect("valid regex")
});
