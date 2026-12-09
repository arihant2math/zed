//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/runconfig/filters/RegexpFileLinkFilter.kt

use std::sync::LazyLock;

use regex::{Captures, Regex};
use rover_base::vfs::VfsPath;
use rover_db::RoverDb;

use super::{Filter, FilterResult};

macro_rules! file_position_re {
    () => {
        r"((?:[a-zA-Z]:)?[0-9 a-z_A-Z\-\\./]+):([0-9]+)(?::([0-9]+))?"
    };
}
pub(crate) use file_position_re;

static RUSTC_ABSOLUTE_PATH_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^/rustc/(?-u:\w)+/(.*)$").expect("invariant: valid regex"));

/// Base class for regexp-based output filters that extract
/// source code location from the output and add corresponding hyperlinks.
pub struct RegexpFileLinkFilter {
    cargo_project_directory: VfsPath,
    line_pattern: Regex,
}

impl RegexpFileLinkFilter {
    pub const FILE_POSITION_RE: &'static str = file_position_re!();

    /// `line_reg_exp` must contain [`Self::FILE_POSITION_RE`] and no `^` and `$` anchors.
    pub fn new(cargo_project_directory: VfsPath, line_reg_exp: &str) -> RegexpFileLinkFilter {
        assert!(line_reg_exp.contains(Self::FILE_POSITION_RE));
        assert!(!line_reg_exp.contains(['^', '$']));
        let line_pattern = Regex::new(&format!(
            "^(?:{line_reg_exp})(?:\r\n|[\n\u{b}\u{c}\r\u{85}\u{2028}\u{2029}])?$"
        ))
        .expect("invariant: line regexp is valid");
        RegexpFileLinkFilter {
            cargo_project_directory,
            line_pattern,
        }
    }

    pub fn cargo_project_directory(&self) -> &VfsPath {
        &self.cargo_project_directory
    }

    pub fn match_line<'a>(&self, line: &'a str) -> Option<Captures<'a>> {
        self.line_pattern.captures(line)
    }

    fn zero_based_number(number: &str) -> u32 {
        number
            .parse::<i64>()
            .map_or(0, |it| it.saturating_sub(1).clamp(0, i64::from(i32::MAX)) as u32)
    }

    fn resolve_file_path(&self, db: &RoverDb, file_name: &str) -> Option<ResolvedPath> {
        todo!()
    }

    fn resolve_cargo_path(&self, db: &RoverDb, path: &str) -> Option<ResolvedPath> {
        todo!()
    }

    fn resolve_stdlib_path(&self, db: &RoverDb, path: &str) -> Option<ResolvedPath> {
        todo!()
    }

    /// `/rustc/<commit hash>/src/libstd/...` -> `src/libstd/...`
    fn normalize_std_lib_path(path: &str) -> &str {
        match RUSTC_ABSOLUTE_PATH_RE.captures(path) {
            Some(captures) => captures.get(1).map_or(path, |it| it.as_str()),
            None => path,
        }
    }

    fn get_sysroot(db: &RoverDb) -> Option<String> {
        todo!()
    }

    fn get_cargo_root(db: &RoverDb) -> String {
        todo!()
    }
}

impl Filter for RegexpFileLinkFilter {
    /// `line` is a single line, with the line separator included.
    fn apply_filter(
        &self,
        db: &RoverDb,
        line: &str,
        entire_length: usize,
    ) -> Option<FilterResult> {
        todo!()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ResolvedPath {
    pub file: VfsPath,
    pub kind: ResolvedPathKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ResolvedPathKind {
    Workspace,
    Stdlib,
    CargoDependency,
    Unknown,
}
