//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/runconfig/filters/RsBacktraceFilter.kt

use std::sync::LazyLock;

use regex::Regex;
use rover_base::vfs::VfsPath;
use rover_cargo::project::workspace::CargoWorkspace;
use rover_db::RoverDb;

use super::regexp_file_link_filter::file_position_re;
use super::{Filter, FilterResult, FilterResultItem, RegexpFileLinkFilter};

static FUNCTION_PATTERN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(\s*\d+:\s+(?:0x[a-f0-9]+ - )?)(.+?)(::h[0-9a-f]+)?$")
        .expect("invariant: valid regex")
});

/// Adds features to stack backtraces:
/// - Wrap function calls into hyperlinks to source code.
/// - Turn source code links into hyperlinks.
/// - Dims function hash codes to reduce noise.
#[derive(Default)]
pub struct RsBacktraceFilter {
    cargo_project_dir: Option<VfsPath>,
    workspace: Option<CargoWorkspace>,
}

impl RsBacktraceFilter {
    pub const LINE_REGEX: &'static str = concat!(r"\s+at ", file_position_re!());

    pub fn new(
        cargo_project_dir: Option<VfsPath>,
        workspace: Option<CargoWorkspace>,
    ) -> RsBacktraceFilter {
        RsBacktraceFilter {
            cargo_project_dir,
            workspace,
        }
    }

    fn backtrace_item_filters(&self, db: &RoverDb) -> Vec<RsBacktraceItemFilter> {
        todo!()
    }

    fn source_link_filters(&self, db: &RoverDb) -> Vec<RegexpFileLinkFilter> {
        todo!()
    }
}

impl Filter for RsBacktraceFilter {
    fn apply_filter(
        &self,
        db: &RoverDb,
        line: &str,
        entire_length: usize,
    ) -> Option<FilterResult> {
        todo!()
    }
}

/// Adds hyperlinks to function names in backtraces.
pub struct RsBacktraceItemFilter {
    pub workspace: Option<CargoWorkspace>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BacktraceRecord {
    pub header: String,
    pub function_name: String,
    pub function_hash: Option<String>,
}

impl RsBacktraceItemFilter {
    /// The key of the text attributes used to dim function hashes.
    pub const DIMMED_TEXT: &'static str = "org.rust.DIMMED_TEXT";
    pub const SKIP_PREFIXES: [&'static str; 5] = [
        "std::rt::lang_start",
        "std::panicking",
        "std::sys::backtrace",
        "std::sys::imp::backtrace",
        "core::panicking",
    ];

    pub fn new(workspace: Option<CargoWorkspace>) -> RsBacktraceItemFilter {
        RsBacktraceItemFilter { workspace }
    }

    pub fn parse_backtrace_record(line: &str) -> Option<BacktraceRecord> {
        let captures = FUNCTION_PATTERN.captures(line)?;
        Some(BacktraceRecord {
            header: captures.get(1)?.as_str().to_owned(),
            function_name: captures.get(2)?.as_str().to_owned(),
            function_hash: captures.get(3).map(|it| it.as_str().to_owned()),
        })
    }

    fn extract_fn_hyperlink(
        &self,
        db: &RoverDb,
        func_name: &str,
        start: usize,
        end: usize,
    ) -> Option<FilterResultItem> {
        todo!()
    }
}

impl Filter for RsBacktraceItemFilter {
    fn apply_filter(
        &self,
        db: &RoverDb,
        line: &str,
        entire_length: usize,
    ) -> Option<FilterResult> {
        todo!()
    }
}
