//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/runconfig/filters/RegexpFileLinkFilter.kt

use std::sync::LazyLock;

use camino::Utf8Path;
use regex::{Captures, Regex};
use rover_base::vfs::VfsPath;
use rover_cargo::project::settings::RustProjectSettingsService;
use rover_db::RoverDb;

use super::{Filter, FilterResult, HyperlinkInfo};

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
        number.parse::<i64>().map_or(0, |it| {
            it.saturating_sub(1).clamp(0, i64::from(i32::MAX)) as u32
        })
    }

    fn resolve_file_path(&self, db: &RoverDb, file_name: &str) -> Option<ResolvedPath> {
        let path = file_name.replace('\\', "/");
        let workspace_file = db
            .vfs()
            .find_file(&self.cargo_project_directory)
            .and_then(|directory| directory.find_file_by_relative_path(&path));
        if let Some(file) = workspace_file {
            return Some(ResolvedPath {
                file: file.path(),
                kind: ResolvedPathKind::Workspace,
            });
        }

        let external_path = self
            .resolve_stdlib_path(db, file_name)
            .or_else(|| self.resolve_cargo_path(db, file_name));
        if external_path.is_some() {
            return external_path;
        }

        self.find_absolute_file(db, &path).map(|file| ResolvedPath {
            file,
            kind: ResolvedPathKind::Unknown,
        })
    }

    fn resolve_cargo_path(&self, db: &RoverDb, path: &str) -> Option<ResolvedPath> {
        let relative = path.strip_prefix("/cargo")?;
        let cargo_root = Self::get_cargo_root(db);
        let full_path = if cargo_root.is_empty() {
            relative.to_owned()
        } else if relative.is_empty() {
            cargo_root
        } else {
            format!(
                "{}/{}",
                cargo_root.trim_end_matches('/'),
                relative.trim_start_matches('/')
            )
        };
        self.find_absolute_file(db, &full_path)
            .or_else(|| self.find_in_other_registry(db, &full_path))
            .map(|file| ResolvedPath {
                file,
                kind: ResolvedPathKind::CargoDependency,
            })
    }

    /// Cargo names registry directories `<host>-<hash of the registry URL and Cargo version>`, so
    /// the backtrace of a binary built by another Cargo refers to a directory that does not exist
    /// here. Looks the file up in the registry directories of the same host instead.
    fn find_in_other_registry(&self, db: &RoverDb, full_path: &str) -> Option<VfsPath> {
        let (sources, rest) = full_path.split_once("/registry/src/")?;
        let (registry, relative) = rest.split_once('/')?;
        let (host, hash) = registry.rsplit_once('-')?;
        if hash.len() != 16 || !hash.bytes().all(|it| it.is_ascii_hexdigit()) {
            return None;
        }
        let sources_dir = db.vfs().find_file(
            &self
                .cargo_project_directory
                .join(&format!("{sources}/registry/src")),
        )?;
        let prefix = format!("{host}-");
        sources_dir
            .children()
            .into_iter()
            .filter(|it| it.name().starts_with(&prefix) && it.name() != registry)
            .find_map(|it| it.find_file_by_relative_path(relative))
            .map(|file| file.path())
    }

    fn resolve_stdlib_path(&self, db: &RoverDb, path: &str) -> Option<ResolvedPath> {
        let sysroot = Self::get_sysroot(db)?;
        let normalized_path = Self::normalize_std_lib_path(path);
        let full_path = format!("{sysroot}/lib/rustlib/src/rust/{normalized_path}");
        self.find_absolute_file(db, &full_path)
            .map(|file| ResolvedPath {
                file,
                kind: ResolvedPathKind::Stdlib,
            })
    }

    /// Looks `path` up in the file system of the project directory; relative paths never resolve.
    fn find_absolute_file(&self, db: &RoverDb, path: &str) -> Option<VfsPath> {
        if !path.starts_with('/') && !Utf8Path::new(path).is_absolute() {
            return None;
        }
        let path = self.cargo_project_directory.join(path);
        db.vfs().find_file(&path).map(|file| file.path())
    }

    /// `/rustc/<commit hash>/src/libstd/...` -> `src/libstd/...`
    fn normalize_std_lib_path(path: &str) -> &str {
        match RUSTC_ABSOLUTE_PATH_RE.captures(path) {
            Some(captures) => captures.get(1).map_or(path, |it| it.as_str()),
            None => path,
        }
    }

    fn get_sysroot(db: &RoverDb) -> Option<String> {
        let projects = db.cargo_projects()?.all_projects();
        let project = projects.first()?;
        Some(project.rustc_info()?.sysroot.clone())
    }

    fn get_cargo_root(db: &RoverDb) -> String {
        db.try_service::<RustProjectSettingsService>()
            .and_then(|settings| settings.toolchain())
            .and_then(|toolchain| toolchain.location().parent().map(|it| it.to_string()))
            .unwrap_or_else(|| "null".to_owned())
    }
}

impl Filter for RegexpFileLinkFilter {
    /// `line` is a single line, with the line separator included.
    fn apply_filter(&self, db: &RoverDb, line: &str, entire_length: usize) -> Option<FilterResult> {
        let captures = self.match_line(line)?;
        let file_group = captures.get(1)?;
        let line_number = captures
            .get(2)
            .map_or(0, |it| Self::zero_based_number(it.as_str()));
        let column_number = captures
            .get(3)
            .map_or(0, |it| Self::zero_based_number(it.as_str()));

        let line_start = entire_length.saturating_sub(line.len());

        let file = self.resolve_file_path(db, file_group.as_str());
        let grayed_out = file
            .as_ref()
            .is_some_and(|it| it.kind != ResolvedPathKind::Workspace);
        let link = file.map(|it| HyperlinkInfo::OpenFile {
            file: it.file,
            line: line_number,
            column: column_number,
        });

        let end = captures
            .get(3)
            .or_else(|| captures.get(2))
            .unwrap_or(file_group)
            .end();
        Some(FilterResult::single(
            line_start + file_group.start(),
            line_start + end,
            link,
            grayed_out,
        ))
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
