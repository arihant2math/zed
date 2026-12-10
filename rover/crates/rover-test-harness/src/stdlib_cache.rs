//! Process-global caches of the expensive parts of project descriptors: the toolchain, the
//! standard library parsed and stub-indexed once per test binary, and the compiled
//! `test-proc-macros` package.
//!
//! A [`PrebuiltStdlib`] is mounted into each test database by interning its files first in a
//! fresh [`Vfs`] (so they get the same [`FileId`]s as when it was built) and inserting the
//! prebuilt index entries; texts are read and stubs rebuilt lazily for the files a test touches.

use std::path::Path;
use std::sync::{Arc, LazyLock, OnceLock};

use camino::{Utf8Path, Utf8PathBuf};
use rover_base::cancel::CancellationSource;
use rover_base::experiments::{Experiments, RsExperiments};
use rover_base::ids::FileId;
use rover_base::vfs::{Vfs, VfsPath};
use rover_cargo::cargo::{CargoConfig, CfgOptions};
use rover_cargo::project::model::RustcInfo;
use rover_cargo::project::workspace::{CargoWorkspaceDataPackage, PackageOrigin, StandardLibrary};
use rover_cargo::toolchain::tools::{
    Cargo, CargoProjectContext, CargoProjectInfo, RustcExt, StdlibCargoInProject,
};
use rover_cargo::toolchain::{RsToolchainBase, suggest};
use rover_core::stubs::stub_builder::build_stub_tree;
use rover_core::stubs::stub_indexing::index_stub_tree;
use rover_db::RoverDb;
use rover_db::index::{IndexEntry, IndexSink};
use rover_syntax::parser::parse_file;

/// The toolchain tests run against, with the information descriptors need from it.
pub struct TestToolchain {
    pub toolchain: Arc<dyn RsToolchainBase>,
    pub rustc_info: Option<RustcInfo>,
    pub cfg_options: CfgOptions,
    /// The `rust-src` sources, if installed.
    pub stdlib_src: Option<Utf8PathBuf>,
    hardcoded_stdlib: OnceLock<Option<StandardLibrary>>,
    actual_stdlib: OnceLock<Option<StandardLibrary>>,
}

impl TestToolchain {
    fn discover() -> Option<TestToolchain> {
        let toolchain = suggest()?;
        let rustc = toolchain.rustc();
        let here = Utf8Path::new(".");
        let rustc_info = rustc
            .get_sysroot(here)
            .map(|sysroot| RustcInfo::new(sysroot, rustc.query_version(Some(here))));
        let cfg_options = rustc.get_cfg_options(None);
        let stdlib_src = rustc.get_stdlib_from_sysroot(here);
        Some(TestToolchain {
            toolchain,
            rustc_info,
            cfg_options,
            stdlib_src,
            hardcoded_stdlib: OnceLock::new(),
            actual_stdlib: OnceLock::new(),
        })
    }

    fn rustc_version(&self) -> Option<&rover_cargo::toolchain::impl_::RustcVersion> {
        self.rustc_info.as_ref()?.version.as_ref()
    }

    /// The standard library with the hardcoded crate graph, `StandardLibrary.fromFile` with
    /// `FETCH_ACTUAL_STDLIB_METADATA` disabled.
    pub fn hardcoded_stdlib(&self) -> Option<&StandardLibrary> {
        self.hardcoded_stdlib
            .get_or_init(|| {
                let _hardcoded = Experiments::override_on_thread(
                    RsExperiments::FETCH_ACTUAL_STDLIB_METADATA,
                    false,
                );
                StandardLibrary::from_path(
                    None,
                    self.stdlib_src.as_deref()?,
                    self.rustc_version(),
                    None,
                    &CargoConfig::default(),
                    false,
                )
            })
            .as_ref()
    }

    /// The standard library with the crate graph from `cargo metadata`, the
    /// `WithActualStdlibRustProjectDescriptor` variant.
    pub fn actual_stdlib(&self) -> Option<&StandardLibrary> {
        self.actual_stdlib
            .get_or_init(|| {
                let _actual = Experiments::override_on_thread(
                    RsExperiments::FETCH_ACTUAL_STDLIB_METADATA,
                    true,
                );
                let cargo = Cargo::new(self.toolchain.clone(), false);
                let source = CancellationSource::new();
                let token = source.token();
                let stdlib_cargo = StdlibCargoInProject {
                    cargo: &cargo,
                    context: &NoProjectContext,
                    owner: &token,
                };
                StandardLibrary::from_path(
                    Some(&stdlib_cargo),
                    self.stdlib_src.as_deref()?,
                    self.rustc_version(),
                    self.rustc_info
                        .as_ref()
                        .and_then(|it| it.rustup_active_toolchain.as_deref()),
                    &CargoConfig::default(),
                    false,
                )
            })
            .as_ref()
    }
}

/// Cargo invocations outside of any test project.
struct NoProjectContext;

impl CargoProjectContext for NoProjectContext {
    fn find_cargo_project(
        &self,
        _additional_args: &[String],
        _working_directory: Option<&Utf8Path>,
    ) -> Option<CargoProjectInfo> {
        None
    }

    fn use_offline(&self) -> bool {
        true
    }
}

static TOOLCHAIN: LazyLock<Option<TestToolchain>> = LazyLock::new(TestToolchain::discover);

/// The toolchain found on this machine, looked up once per test binary.
pub fn test_toolchain() -> Option<&'static TestToolchain> {
    TOOLCHAIN.as_ref()
}

struct PrebuiltFile {
    path: VfsPath,
    entries: Vec<IndexEntry>,
}

/// The standard library sources with their stub index entries, built once and mounted into
/// every test database that needs them.
pub struct PrebuiltStdlib {
    stdlib: StandardLibrary,
    library_roots: Vec<VfsPath>,
    files: Vec<PrebuiltFile>,
}

impl PrebuiltStdlib {
    /// Parses and stub-indexes every Rust file in the package roots of `stdlib`.
    pub fn build(stdlib: &StandardLibrary) -> PrebuiltStdlib {
        let mut library_roots: Vec<VfsPath> = stdlib
            .crates()
            .iter()
            .map(|pkg| VfsPath::parse(&pkg.content_root_url))
            .collect();
        library_roots.sort_by(|a, b| a.as_str().cmp(b.as_str()));
        library_roots.dedup();
        let mut paths = Vec::new();
        for root in &library_roots {
            if let Some(local) = root.as_local() {
                collect_rust_files(local.as_std_path(), &mut paths);
            }
        }
        paths.sort();
        paths.dedup();
        let files = index_in_parallel(&paths);
        PrebuiltStdlib {
            stdlib: stdlib.clone(),
            library_roots,
            files,
        }
    }

    pub fn stdlib(&self) -> &StandardLibrary {
        &self.stdlib
    }

    /// The content roots of the stdlib packages.
    pub fn library_roots(&self) -> &[VfsPath] {
        &self.library_roots
    }

    pub fn file_count(&self) -> usize {
        self.files.len()
    }

    pub fn paths(&self) -> impl ExactSizeIterator<Item = &VfsPath> {
        self.files.iter().map(|it| &it.path)
    }

    /// The id the `index`-th file gets once interned into a fresh VFS.
    fn file_id(index: usize) -> FileId {
        FileId(u32::try_from(index).expect("invariant: fewer than 2^32 stdlib files"))
    }

    /// Interns the stdlib files into `vfs`, which must not have interned anything yet, so that
    /// they get the ids the index entries were built with.
    #[track_caller]
    pub fn intern_into(&self, vfs: &Vfs) {
        for (index, file) in self.files.iter().enumerate() {
            let file_id = vfs.intern(&file.path);
            assert_eq!(
                file_id,
                PrebuiltStdlib::file_id(index),
                "the stdlib must be interned into a fresh VFS"
            );
        }
    }

    /// Inserts the prebuilt index entries into `db`, whose VFS got the stdlib files through
    /// [`PrebuiltStdlib::intern_into`]. The stub builder and indexer of `db` must already be
    /// registered, as registering them re-indexes only the files `db` loaded.
    pub fn mount(&self, db: &RoverDb) {
        for (index, file) in self.files.iter().enumerate() {
            let file_id = PrebuiltStdlib::file_id(index);
            debug_assert_eq!(db.vfs().path(file_id).as_ref(), Some(&file.path));
            if !file.entries.is_empty() {
                db.index().update_file(file_id, file.entries.clone());
            }
        }
    }
}

fn collect_rust_files(dir: &Path, out: &mut Vec<Utf8PathBuf>) {
    for entry in walkdir::WalkDir::new(dir).sort_by_file_name() {
        let Ok(entry) = entry else { continue };
        if !entry.file_type().is_file() {
            continue;
        }
        if entry.path().extension().is_some_and(|ext| ext == "rs")
            && let Ok(path) = Utf8PathBuf::from_path_buf(entry.into_path())
        {
            out.push(path);
        }
    }
}

fn index_file(file_id: FileId, path: &Utf8Path) -> PrebuiltFile {
    let path_buf = VfsPath::new_local(path);
    let Ok(text) = std::fs::read_to_string(path) else {
        return PrebuiltFile {
            path: path_buf,
            entries: Vec::new(),
        };
    };
    let root = parse_file(&text, file_id).syntax_node();
    let mut sink = IndexSink::new();
    if let Some(tree) = build_stub_tree(file_id, &root) {
        index_stub_tree(file_id, &tree, &mut sink);
    }
    PrebuiltFile {
        path: path_buf,
        entries: sink.into_entries(),
    }
}

fn index_in_parallel(paths: &[Utf8PathBuf]) -> Vec<PrebuiltFile> {
    let threads = std::thread::available_parallelism()
        .map_or(1, |it| it.get())
        .min(16);
    let chunk = paths.len().div_ceil(threads).max(1);
    let mut files: Vec<PrebuiltFile> = Vec::with_capacity(paths.len());
    std::thread::scope(|scope| {
        let handles: Vec<_> = paths
            .chunks(chunk)
            .enumerate()
            .map(|(chunk_index, chunk_paths)| {
                scope.spawn(move || {
                    chunk_paths
                        .iter()
                        .enumerate()
                        .map(|(offset, path)| {
                            index_file(PrebuiltStdlib::file_id(chunk_index * chunk + offset), path)
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        for handle in handles {
            files.extend(handle.join().expect("stdlib indexing panicked"));
        }
    });
    files
}

static PREBUILT_STDLIB: LazyLock<Option<Arc<PrebuiltStdlib>>> = LazyLock::new(|| {
    let stdlib = test_toolchain()?.hardcoded_stdlib()?;
    Some(Arc::new(PrebuiltStdlib::build(stdlib)))
});

static PREBUILT_ACTUAL_STDLIB: LazyLock<Option<Arc<PrebuiltStdlib>>> = LazyLock::new(|| {
    let stdlib = test_toolchain()?.actual_stdlib()?;
    Some(Arc::new(PrebuiltStdlib::build(stdlib)))
});

/// The hardcoded standard library of the test toolchain, prebuilt once per test binary.
pub fn prebuilt_stdlib() -> Option<Arc<PrebuiltStdlib>> {
    PREBUILT_STDLIB.clone()
}

/// The standard library with its actual crate graph, prebuilt once per test binary.
pub fn prebuilt_actual_stdlib() -> Option<Arc<PrebuiltStdlib>> {
    PREBUILT_ACTUAL_STDLIB.clone()
}

/// A custom stdlib (`WithCustomStdlibRustProjectDescriptor`), prebuilt once per path.
pub fn prebuilt_custom_stdlib(path: &Utf8Path) -> Option<Arc<PrebuiltStdlib>> {
    static CACHE: LazyLock<dashmap::DashMap<Utf8PathBuf, Option<Arc<PrebuiltStdlib>>>> =
        LazyLock::new(dashmap::DashMap::new);
    CACHE
        .entry(path.to_owned())
        .or_insert_with(|| {
            let rustc_version = test_toolchain()
                .and_then(|it| it.rustc_info.as_ref())
                .and_then(|it| it.version.as_ref());
            let _hardcoded =
                Experiments::override_on_thread(RsExperiments::FETCH_ACTUAL_STDLIB_METADATA, false);
            let stdlib = StandardLibrary::from_path(
                None,
                path,
                rustc_version,
                None,
                &CargoConfig::default(),
                false,
            )?;
            Some(Arc::new(PrebuiltStdlib::build(&stdlib)))
        })
        .clone()
}

/// `WithProcMacros.TEST_PROC_MACROS`.
pub const TEST_PROC_MACROS: &str = "test-proc-macros";

/// The `test-proc-macros` package compiled once per test binary, `ProcMacroPackageHolder`.
/// The sources are copied out of the intellij-rust checkout into a stable temporary directory,
/// so that building them never writes into the checkout and later runs reuse the build.
///
/// The copy is pinned to the toolchain of the test sysroot (whose proc-macro server expands
/// the macros) with a `rust-toolchain.toml`: rustup would otherwise pick the toolchain for
/// the temporary directory, which need not be the one the sysroot was queried for.
pub fn proc_macro_package() -> Result<&'static CargoWorkspaceDataPackage, &'static str> {
    static PACKAGE: LazyLock<Result<CargoWorkspaceDataPackage, String>> =
        LazyLock::new(build_proc_macro_package);
    PACKAGE.as_ref().map_err(String::as_str)
}

/// `ProcMacroPackageHolder.skipTestReason`.
pub fn proc_macro_skip_reason() -> Option<String> {
    if test_toolchain().is_none() {
        return Some("No toolchain".to_owned());
    }
    None
}

fn build_proc_macro_package() -> Result<CargoWorkspaceDataPackage, String> {
    let toolchain = test_toolchain().ok_or("No toolchain")?;
    let sources = crate::util::intellij_rust_root()
        .join("testData")
        .join(TEST_PROC_MACROS);
    let sysroot = toolchain.rustc_info.as_ref().map(|it| it.sysroot.as_str());
    let parent = std::env::temp_dir().join(format!(
        "rover-proc-macros-{:016x}",
        stable_hash(sysroot.unwrap_or_default())
    ));
    let target = parent.join(TEST_PROC_MACROS);
    if !target.join("Cargo.toml").exists() {
        // Test binaries run in parallel processes: copy into a private directory first and
        // move it into place atomically, so that no process sees a partial copy.
        let staging = parent.join(format!("{TEST_PROC_MACROS}.{}", std::process::id()));
        copy_dir(&sources, &staging)
            .and_then(|()| match sysroot {
                Some(sysroot) => std::fs::write(
                    staging.join("rust-toolchain.toml"),
                    format!("[toolchain]\npath = {}\n", toml_string(sysroot)),
                ),
                None => Ok(()),
            })
            .map_err(|error| format!("cannot copy {}: {error}", sources.display()))?;
        if std::fs::rename(&staging, &target).is_err() {
            let _ = std::fs::remove_dir_all(&staging);
        }
    }
    let project_dir = Utf8PathBuf::from_path_buf(target)
        .map_err(|path| format!("non UTF-8 path {}", path.display()))?;
    let _build_scripts =
        Experiments::override_on_thread(RsExperiments::EVALUATE_BUILD_SCRIPTS, true);
    let cargo = Cargo::new(toolchain.toolchain.clone(), false);
    let source = CancellationSource::new();
    let description = cargo
        .full_project_description(
            &NoProjectContext,
            &source.token(),
            &project_dir,
            &[],
            toolchain.rustc_version(),
            &|_| None,
        )
        .map_err(|error| format!("Proc macro crate is not compiled successfully: {error}"))?;
    let mut package = description
        .workspace_data
        .packages
        .into_iter()
        .find(|it| it.name == TEST_PROC_MACROS)
        .ok_or("test-proc-macros is missing from the cargo metadata")?;
    package.origin = PackageOrigin::Dependency;
    Ok(package)
}

/// FNV-1a, stable across runs and toolchains unlike `DefaultHasher`.
fn stable_hash(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// `text` as a TOML basic string.
fn toml_string(text: &str) -> String {
    let mut quoted = String::with_capacity(text.len() + 2);
    quoted.push('"');
    for ch in text.chars() {
        match ch {
            '"' => quoted.push_str("\\\""),
            '\\' => quoted.push_str("\\\\"),
            ch if ch.is_control() => quoted.push_str(&format!("\\u{:04X}", u32::from(ch))),
            ch => quoted.push(ch),
        }
    }
    quoted.push('"');
    quoted
}

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let destination = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            if entry.file_name() != "target" {
                copy_dir(&entry.path(), &destination)?;
            }
        } else {
            std::fs::copy(entry.path(), destination)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use rover_core::stubs::stub_indexing::{RS_NAMED_ELEMENT_INDEX, register_stub_indexing};
    use rover_db::GlobalSearchScope;
    use smol_str::SmolStr;

    use super::*;

    #[test]
    fn prebuilt_stdlib_mounts_into_fresh_databases() {
        let Some(stdlib) = prebuilt_stdlib() else {
            eprintln!("no toolchain with rust-src, skipping");
            return;
        };
        assert!(stdlib.file_count() > 100, "{}", stdlib.file_count());
        assert!(
            stdlib
                .paths()
                .any(|it| it.as_str().ends_with("core/src/option.rs"))
        );

        let mount = || {
            let vfs = Arc::new(Vfs::new());
            stdlib.intern_into(&vfs);
            let db = RoverDb::with_vfs(vfs);
            register_stub_indexing(&db);
            stdlib.mount(&db);
            db
        };
        let db = mount();
        let started = Instant::now();
        let second = mount();
        let elapsed = started.elapsed();
        eprintln!("mounting the prebuilt stdlib took {elapsed:?}");

        for db in [&db, &second] {
            let options = db.stub_index_get(
                &RS_NAMED_ELEMENT_INDEX,
                &SmolStr::new("Option"),
                &GlobalSearchScope::All,
            );
            let (file_id, stub_id) = options
                .iter()
                .copied()
                .find(|(file_id, _)| {
                    db.file_path(*file_id)
                        .is_some_and(|it| it.as_str().ends_with("core/src/option.rs"))
                })
                .expect("`Option` is indexed in core/src/option.rs");
            // The stub tree rebuilt lazily from the file on disk agrees with the prebuilt
            // index.
            let tree = db.file_stub(file_id).expect("a stub tree");
            assert!(tree.get(stub_id).is_some());
            assert!(!db.is_ast_loaded(file_id));
        }
    }
}
