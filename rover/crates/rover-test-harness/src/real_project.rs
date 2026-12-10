//! Ported from intellij-rust: src/test/kotlin/org/rustPerformanceTests/RsRealProjectTestBase.kt
//! Ported from intellij-rust: src/test/kotlin/org/rustPerformanceTests/RsProfileTestBase.kt
//!
//! Tests on real-world Cargo projects cloned next to the test data: the project is copied into
//! the directory of a [`ToolchainFixture`] and loaded with Cargo.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::Instant;

use rover_base::experiments::RsExperiments;
use rover_base::ids::FileId;
use rover_base::vfs::{Vfs, VfsPath};
use rover_core::psi::ext::RsElementExt;
use rover_core::psi::rs_file::RsFile;
use rover_db::{Change, RoverDb};

use crate::fixture::RsTestBase;
use crate::hooks::{MacroExpansionScope, expect_hook};
use crate::toolchain::{RsWithToolchainTestBase, ToolchainFixture};
use crate::util::rover_root;

/// The directory real projects are cloned into: `ROVER_REAL_PROJECTS_DIR`, by default
/// `rover/testdata/real_projects` (`testData` of intellij-rust).
pub fn real_projects_dir() -> PathBuf {
    std::env::var_os("ROVER_REAL_PROJECTS_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| rover_root().join("testdata/real_projects"))
}

/// A real-world project, `RsRealProjectTestBase.RealProjectInfo`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RealProjectInfo {
    pub name: String,
    /// The path of the project below [`real_projects_dir`].
    pub path: String,
    pub repository: String,
    /// Paths relative to the project not to copy.
    pub exclude: Vec<String>,
}

impl RealProjectInfo {
    pub fn new(name: &str, path: &str, repository: &str) -> RealProjectInfo {
        RealProjectInfo {
            name: name.to_owned(),
            path: path.to_owned(),
            repository: repository.to_owned(),
            exclude: Vec::new(),
        }
    }

    /// Whether the project is cloned into [`real_projects_dir`].
    pub fn is_cloned(&self) -> bool {
        real_projects_dir().join(&self.path).is_dir()
    }

    /// Why a test on the project cannot run: the project is not cloned.
    pub fn skip_reason(&self) -> Option<String> {
        (!self.is_cloned()).then(|| {
            format!(
                "the real project `{}` is not cloned: git clone {} {}",
                self.name,
                self.repository,
                real_projects_dir().join(&self.name).display()
            )
        })
    }

    pub fn rustc() -> RealProjectInfo {
        RealProjectInfo {
            exclude: [
                "src/llvm",
                "src/llvm-emscripten",
                "src/binaryen",
                "src/test",
                "src/ci",
                "src/rt",
                "src/compiler-rt",
                "src/jemalloc",
                "build",
                "tmp",
            ]
            .map(str::to_owned)
            .to_vec(),
            ..RealProjectInfo::new("rust", "rust", "https://github.com/rust-lang/rust")
        }
    }

    pub fn cargo() -> RealProjectInfo {
        RealProjectInfo::new("cargo", "cargo", "https://github.com/rust-lang/cargo")
    }

    pub fn mysql_async() -> RealProjectInfo {
        RealProjectInfo::new(
            "mysql_async",
            "mysql_async",
            "https://github.com/blackbeam/mysql_async",
        )
    }

    pub fn tokio() -> RealProjectInfo {
        RealProjectInfo::new("tokio", "tokio", "https://github.com/tokio-rs/tokio")
    }

    pub fn bevy() -> RealProjectInfo {
        RealProjectInfo::new("bevy", "bevy", "https://github.com/bevyengine/bevy")
    }

    pub fn clap() -> RealProjectInfo {
        RealProjectInfo::new("clap", "clap", "https://github.com/clap-rs/clap")
    }

    pub fn diesel() -> RealProjectInfo {
        RealProjectInfo::new("diesel", "diesel", "https://github.com/diesel-rs/diesel")
    }

    pub fn rust_analyzer() -> RealProjectInfo {
        RealProjectInfo::new(
            "rust-analyzer",
            "rust-analyzer",
            "https://github.com/rust-analyzer/rust-analyzer",
        )
    }

    pub fn xi_editor() -> RealProjectInfo {
        RealProjectInfo::new(
            "xi-editor",
            "xi-editor/rust",
            "https://github.com/xi-editor/xi-editor",
        )
    }

    pub fn juniper() -> RealProjectInfo {
        RealProjectInfo::new(
            "juniper",
            "juniper",
            "https://github.com/graphql-rust/juniper",
        )
    }

    pub fn stdarch() -> RealProjectInfo {
        RealProjectInfo::new("stdarch", "stdarch", "https://github.com/rust-lang/stdarch")
    }
}

/// Directories not copied when they are next to a `Cargo.toml`.
const EXCLUDED_DIRECTORY_NAMES: &[&str] = &["target"];

/// `RsRealProjectTestBase`: a toolchain test with build scripts and procedural macros
/// evaluated (`@WithExperimentalFeatures(EVALUATE_BUILD_SCRIPTS, PROC_MACROS)`).
#[derive(Debug, Clone)]
pub struct RsRealProjectTestBase {
    base: RsWithToolchainTestBase,
}

impl RsRealProjectTestBase {
    pub fn new(base: RsTestBase) -> RsRealProjectTestBase {
        RsRealProjectTestBase {
            base: RsWithToolchainTestBase::new(
                base.experimental_feature(RsExperiments::EVALUATE_BUILD_SCRIPTS, true)
                    .experimental_feature(RsExperiments::PROC_MACROS, true),
            ),
        }
    }

    pub fn toolchain_base(&self) -> &RsWithToolchainTestBase {
        &self.base
    }

    pub fn base(&self) -> &RsTestBase {
        self.base.base()
    }

    /// The name of the test method, `name`.
    pub fn name(&self) -> &str {
        self.base().name().unwrap_or("<test>")
    }

    /// Runs `body` like `runTestRunnable`, see [`RsWithToolchainTestBase::run`].
    #[track_caller]
    pub fn run(&self, body: impl FnOnce(&mut ToolchainFixture)) {
        self.base.run(body);
    }
}

/// `openRealProject(info)`: copies the project into the project directory and loads it with
/// Cargo. `None` (after printing how to get it) if the project is not cloned.
#[track_caller]
pub fn open_real_project(f: &mut ToolchainFixture, info: &RealProjectInfo) -> Option<VfsPath> {
    let base = open_real_project_at(f, &real_projects_dir().join(&info.path), &info.exclude);
    if base.is_none() {
        println!(
            "SKIP {}: git clone {} {}",
            info.name,
            info.repository,
            real_projects_dir().join(&info.name).display()
        );
    }
    base
}

#[track_caller]
fn open_real_project_at(
    f: &mut ToolchainFixture,
    project_dir: &Path,
    exclude: &[String],
) -> Option<VfsPath> {
    if !project_dir.is_dir() {
        return None;
    }
    let target = f.cargo_project_directory().clone();
    let target_dir = target
        .as_local()
        .unwrap_or_else(|| panic!("`{target}` is not a local path"))
        .as_std_path()
        .to_path_buf();
    copy_directory(project_dir, project_dir, &target_dir, exclude);
    fully_refresh_directory_in_unit_tests(f.db(), &target);
    f.refresh_workspace();
    Some(target)
}

/// `VfsUtil.copyDirectory` with the filter of `openRealProject`.
#[track_caller]
fn copy_directory(project_dir: &Path, from: &Path, to: &Path, exclude: &[String]) {
    std::fs::create_dir_all(to)
        .unwrap_or_else(|error| panic!("cannot create {}: {error}", to.display()));
    let mut entries: Vec<_> = std::fs::read_dir(from)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", from.display()))
        .filter_map(Result::ok)
        .collect();
    entries.sort_by_key(|it| it.file_name());
    for entry in entries {
        let path = entry.path();
        let is_directory = entry.file_type().is_ok_and(|it| it.is_dir());
        if !is_appropriate(project_dir, &path, is_directory, exclude) {
            continue;
        }
        let destination = to.join(entry.file_name());
        if is_directory {
            copy_directory(project_dir, &path, &destination, exclude);
        } else if entry.file_type().is_ok_and(|it| it.is_file()) {
            std::fs::copy(&path, &destination).unwrap_or_else(|error| {
                panic!(
                    "cannot copy {} to {}: {error}",
                    path.display(),
                    destination.display()
                )
            });
        }
    }
}

fn is_appropriate(project_dir: &Path, file: &Path, is_directory: bool, exclude: &[String]) -> bool {
    let relative_path = file
        .strip_prefix(project_dir)
        .map(|it| it.to_string_lossy().replace('\\', "/"))
        .unwrap_or_default();
    // 1. Ignore excluded files
    if exclude
        .iter()
        .any(|it| relative_path.starts_with(it.as_str()))
    {
        return false;
    }
    let name = file
        .file_name()
        .map(|it| it.to_string_lossy())
        .unwrap_or_default();
    // 2. Ignore hidden files
    if name.starts_with('.') {
        return false;
    }
    // 3. Ignore excluded directories in the root of a package
    if is_directory
        && EXCLUDED_DIRECTORY_NAMES.contains(&&*name)
        && file
            .parent()
            .is_some_and(|parent| parent.join("Cargo.toml").is_file())
    {
        return false;
    }
    true
}

/// `fullyRefreshDirectoryInUnitTests`: makes the database see what is on disk below
/// `directory`.
#[track_caller]
pub fn fully_refresh_directory_in_unit_tests(db: &RoverDb, directory: &VfsPath) {
    let mut change = Change::new();
    change.reload_file(directory.clone());
    db.apply_change(change)
        .unwrap_or_else(|error| panic!("cannot refresh {directory}: {error}"));
}

/// `VirtualFile.findDescendants(filter)`: the files (not directories) below `directory`
/// accepted by `filter`.
pub fn find_descendants(
    vfs: &Vfs,
    directory: FileId,
    filter: impl Fn(&VfsPath) -> bool,
) -> Vec<FileId> {
    let mut result = Vec::new();
    let mut pending = vec![directory];
    while let Some(file_id) = pending.pop() {
        if vfs.is_directory(file_id) {
            let mut children = vfs.children(file_id);
            children.sort_by_key(|it| std::cmp::Reverse(vfs.path(*it)));
            pending.extend(children);
            continue;
        }
        if vfs.path(file_id).is_some_and(|path| filter(&path)) {
            result.push(file_id);
        }
    }
    result
}

/// `VirtualFile.findDescendantRustFiles(project)`: the Rust files below `directory` belonging
/// to a crate of a Cargo workspace.
pub fn find_descendant_rust_files(db: &RoverDb, directory: &VfsPath) -> Vec<RsFile> {
    let vfs = db.vfs();
    let Some(directory) = vfs.file_id(directory) else {
        return Vec::new();
    };
    find_descendants(vfs, directory, |path| path.extension() == Some("rs"))
        .into_iter()
        .filter_map(|file_id| RsFile::from_file_id(db, file_id))
        .filter(|file| file.crate_root(db).is_some() && file.cargo_workspace(db).is_some())
        .collect()
}

/// `RsPerfTestBase.openProject`: opens the project with all macros expanded, failing if the
/// project is not cloned.
#[track_caller]
pub fn open_perf_project(f: &mut ToolchainFixture, info: &RealProjectInfo) -> VfsPath {
    let name = f.test_base().name().unwrap_or("<test>").to_owned();
    expect_hook(
        f.hooks()
            .set_macro_expansion_scope(f.db(), MacroExpansionScope::All, &name),
    );
    open_real_project(f, info).unwrap_or_else(|| panic!("Can't open project"))
}

/// `profile(label, warmupIterations) { ... }`: runs `action` over and over, printing the time
/// of every run and, after the warmup, the minimum and the median.
pub fn profile(label: &str, warmup_iterations: usize, mut action: impl FnMut()) {
    let mut times: Vec<u128> = Vec::new();
    for i in 0..=i32::MAX as usize {
        let started = Instant::now();
        action();
        let time = started.elapsed().as_millis();

        let iteration = format!("#{}", i + 1);
        let statistics = if i < warmup_iterations {
            "warmup".to_owned()
        } else {
            times.push(time);
            let time_min = times.iter().min().copied().unwrap_or_default();
            format!("min = {time_min} ms, median = {} ms", median(&times))
        };
        println!("{iteration:>5}: {label} in {time:>5} ms  ({statistics})");
    }
}

/// `ObjectUtils.median`: the lower median of the distinct values.
fn median(values: &[u128]) -> u128 {
    let sorted: Vec<u128> = values
        .iter()
        .copied()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    sorted[(sorted.len() - 1) / 2]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn median_of_distinct_values() {
        assert_eq!(median(&[5]), 5);
        assert_eq!(median(&[3, 1, 2]), 2);
        assert_eq!(median(&[4, 1, 3, 2]), 2);
        assert_eq!(median(&[1, 1, 1, 7]), 1);
    }

    #[test]
    fn appropriate_files() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(root.join("Cargo.toml"), "").unwrap();
        let exclude = vec!["src/test".to_owned()];
        assert!(is_appropriate(root, &root.join("src"), true, &exclude));
        assert!(!is_appropriate(
            root,
            &root.join("src/test"),
            true,
            &exclude
        ));
        assert!(!is_appropriate(root, &root.join(".git"), true, &exclude));
        assert!(!is_appropriate(root, &root.join("target"), true, &exclude));
        assert!(is_appropriate(
            root,
            &root.join("src/target"),
            true,
            &exclude
        ));
    }
}
