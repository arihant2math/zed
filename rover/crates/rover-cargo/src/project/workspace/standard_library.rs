//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/project/workspace/StandardLibrary.kt

use std::fs;

use anyhow::{Context, anyhow};
use camino::{Utf8Path, Utf8PathBuf};
use indexmap::{IndexMap, IndexSet};
use rover_base::experiments::RsExperiments;
use rover_base::openapiext::{RsPathManager, is_feature_enabled, is_unit_test_mode};
use rover_base::stdext::HashCode;
use rover_base::vfs::VfsPath;
use rustc_hash::{FxHashMap, FxHashSet};
use semver::Version;

use crate::cargo::{CargoConfig, CargoConstants, CfgOptions, NormalizedBuildTargets};
use crate::toolchain::impl_::{
    CargoMetadata, CargoMetadataDep, CargoMetadataException, CargoMetadataPackage,
    CargoMetadataProject, CargoMetadataResolve, CargoMetadataResolveNode, RustcVersion,
};

use super::{
    CargoWorkspaceData, CargoWorkspaceDataDependency, CargoWorkspaceDataPackage,
    CargoWorkspaceDataTarget, DepKind, DepKindInfo, Edition, LibKind, LibKinds, PackageId,
    PackageOrigin, TargetKind,
};

pub(crate) const STD: &str = "std";
pub(crate) const CORE: &str = "core";
const TEST: &str = "test";

/// A crate of the standard library together with the stdlib crates it depends on.
struct StdlibCrate {
    name: &'static str,
    dependencies: &'static [&'static str],
}

const STDLIB_CRATES: &[StdlibCrate] = &[
    StdlibCrate {
        name: CORE,
        dependencies: &[],
    },
    StdlibCrate {
        name: STD,
        dependencies: &[
            "alloc",
            "panic_unwind",
            "panic_abort",
            CORE,
            "libc",
            "compiler_builtins",
            "profiler_builtins",
            "unwind",
        ],
    },
    StdlibCrate {
        name: "alloc",
        dependencies: &[CORE, "compiler_builtins"],
    },
    StdlibCrate {
        name: "proc_macro",
        dependencies: &[STD],
    },
    StdlibCrate {
        name: TEST,
        dependencies: &[STD, CORE, "libc", "getopts", "term"],
    },
    StdlibCrate {
        name: "libc",
        dependencies: &[],
    },
    StdlibCrate {
        name: "panic_unwind",
        dependencies: &[CORE, "libc", "alloc", "unwind", "compiler_builtins"],
    },
    StdlibCrate {
        name: "compiler_builtins",
        dependencies: &[CORE],
    },
    StdlibCrate {
        name: "profiler_builtins",
        dependencies: &[CORE, "compiler_builtins"],
    },
    StdlibCrate {
        name: "panic_abort",
        dependencies: &[CORE, "libc", "compiler_builtins"],
    },
    StdlibCrate {
        name: "unwind",
        dependencies: &[CORE, "libc", "compiler_builtins"],
    },
    StdlibCrate {
        name: "term",
        dependencies: &[STD, CORE],
    },
    StdlibCrate {
        name: "getopts",
        dependencies: &[STD, CORE],
    },
];

const SRC_ROOTS: [&str; 2] = ["library", "src"];
const LIB_PATHS: [&str; 2] = ["src/lib.rs", "lib.rs"];
const RUSTC_BOOTSTRAP: &str = "RUSTC_BOOTSTRAP";

/// The Cargo operations needed to fetch the actual metadata of the standard library.
pub trait StdlibCargo {
    /// Runs `cargo metadata` in `project_directory`.
    fn fetch_metadata(
        &self,
        project_directory: &Utf8Path,
        build_targets: &[String],
        toolchain_override: Option<&str>,
        environment: &[(&str, &str)],
    ) -> anyhow::Result<CargoMetadataProject>;

    /// Runs `cargo vendor --respect-source-config <dst_path>` in `project_directory`.
    fn vendor_dependencies(
        &self,
        project_directory: &Utf8Path,
        dst_path: &Utf8Path,
        toolchain_override: Option<&str>,
        environment: &[(&str, &str)],
    ) -> anyhow::Result<()>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StandardLibrary {
    pub workspace_data: CargoWorkspaceData,
    pub is_hardcoded: bool,
    pub is_part_of_cargo_project: bool,
}

impl StandardLibrary {
    pub fn crates(&self) -> &[CargoWorkspaceDataPackage] {
        &self.workspace_data.packages
    }

    /// The `rust-src` directory of the toolchain with the sysroot `sysroot` (as printed by
    /// `rustc --print sysroot`), if the component is installed.
    pub fn find_in_sysroot(sysroot: &Utf8Path) -> Option<Utf8PathBuf> {
        let path = sysroot.join("lib/rustlib/src/rust");
        path.is_dir().then_some(path)
    }

    /// Loads the standard library from the sources at `sources`.
    ///
    /// If fetching the actual stdlib metadata is enabled and `cargo` is available, the crate
    /// graph is built from `cargo metadata` of the stdlib packages, otherwise a hardcoded
    /// crate graph is used.
    pub fn from_path(
        cargo: Option<&dyn StdlibCargo>,
        sources: &Utf8Path,
        rustc_version: Option<&RustcVersion>,
        rustup_active_toolchain: Option<&str>,
        cargo_config: &CargoConfig,
        is_part_of_cargo_project: bool,
    ) -> Option<StandardLibrary> {
        let src_dir = StandardLibrary::find_src_dir(sources)?;

        let stdlib = if is_feature_enabled(RsExperiments::FETCH_ACTUAL_STDLIB_METADATA)
            && !is_part_of_cargo_project
        {
            match rustc_version {
                None => {
                    tracing::warn!(
                        "Toolchain version is unknown. Hardcoded stdlib structure will be used"
                    );
                    fetch_hardcoded_stdlib(&src_dir)
                }
                Some(rustc_version) => {
                    let build_targets = if cargo_config.build_targets.is_empty() {
                        vec![rustc_version.host.clone()]
                    } else {
                        cargo_config.build_targets.clone()
                    };
                    let build_targets = NormalizedBuildTargets::new(&build_targets);
                    let fetched = cargo.and_then(|cargo| {
                        fetch_actual_stdlib(
                            cargo,
                            &src_dir,
                            rustc_version,
                            build_targets.as_slice(),
                            rustup_active_toolchain,
                            false,
                        )
                    });
                    if fetched.is_none() {
                        tracing::warn!(
                            "Fetching actual stdlib info failed. Hardcoded stdlib structure will be used"
                        );
                    }
                    fetched.or_else(|| fetch_hardcoded_stdlib(&src_dir))
                }
            }
        } else {
            fetch_hardcoded_stdlib(&src_dir)
        };

        stdlib.map(|stdlib| StandardLibrary {
            is_part_of_cargo_project,
            ..stdlib
        })
    }

    pub fn find_src_dir(sources: &Utf8Path) -> Option<Utf8PathBuf> {
        if !sources.is_dir() {
            return None;
        }
        if sources
            .file_name()
            .is_some_and(|name| SRC_ROOTS.contains(&name))
        {
            return Some(sources.to_owned());
        }
        Some(find_first_existing(sources, &SRC_ROOTS).unwrap_or_else(|| sources.to_owned()))
    }

    /// The packages to add to a workspace. Hardcoded crates get the edition the stdlib of the
    /// toolchain is written in: the one their manifest declares, but at least 2018.
    pub fn as_package_data(
        &self,
        rustc_version: Option<&RustcVersion>,
    ) -> Vec<CargoWorkspaceDataPackage> {
        if !self.is_hardcoded {
            return self.crates().to_vec();
        }
        self.crates()
            .iter()
            .map(|pkg| {
                let edition = match rustc_version {
                    None => Edition::Edition2015,
                    Some(_) => pkg.edition.max(Edition::Edition2018),
                };
                CargoWorkspaceDataPackage {
                    targets: pkg
                        .targets
                        .iter()
                        .map(|target| CargoWorkspaceDataTarget {
                            edition,
                            ..target.clone()
                        })
                        .collect(),
                    edition,
                    ..pkg.clone()
                }
            })
            .collect()
    }
}

fn to_stdlib_id(id: &str) -> PackageId {
    format!("(stdlib) {id}")
}

fn find_first_existing(dir: &Utf8Path, paths: &[&str]) -> Option<Utf8PathBuf> {
    paths
        .iter()
        .map(|path| dir.join(path))
        .find(|path| path.exists())
}

/// The canonical directory of the stdlib crate `name` in `src_dir`.
fn find_package_src_dir(src_dir: &Utf8Path, name: &str) -> Option<Utf8PathBuf> {
    find_first_existing(src_dir, &[name, &format!("lib{name}")])?
        .canonicalize_utf8()
        .ok()
}

/// The edition the manifest of the stdlib crate in `package_src_dir` declares. Editions newer
/// than the latest known one count as the latest one.
fn manifest_edition(package_src_dir: &Utf8Path) -> Option<Edition> {
    let manifest = fs::read_to_string(package_src_dir.join(CargoConstants::MANIFEST_FILE)).ok()?;
    let manifest: toml::Table = manifest.parse().ok()?;
    let edition = manifest.get("package")?.get("edition")?.as_str()?;
    let latest = *Edition::ALL.last()?;
    Edition::ALL
        .into_iter()
        .find(|it| it.presentation() == edition)
        .or_else(|| (edition.parse::<u32>().ok()? > 2021).then_some(latest))
}

fn fetch_hardcoded_stdlib(src_dir: &Utf8Path) -> Option<StandardLibrary> {
    let mut crates: IndexMap<PackageId, CargoWorkspaceDataPackage> = IndexMap::new();

    for lib_info in STDLIB_CRATES {
        let Some(package_src_dir) = find_package_src_dir(src_dir, lib_info.name) else {
            continue;
        };
        let Some(lib_file) = find_first_existing(&package_src_dir, &LIB_PATHS) else {
            continue;
        };
        let edition = manifest_edition(&package_src_dir).unwrap_or(Edition::Edition2015);
        let crate_pkg = CargoWorkspaceDataPackage {
            id: to_stdlib_id(lib_info.name),
            content_root_url: VfsPath::new_local(&package_src_dir).url(),
            name: lib_info.name.to_owned(),
            version: String::new(),
            targets: vec![CargoWorkspaceDataTarget {
                crate_root_url: VfsPath::new_local(&lib_file).url(),
                name: lib_info.name.to_owned(),
                kind: TargetKind::Lib(LibKinds::of(&[LibKind::Lib])),
                edition,
                doctest: true,
                required_features: Vec::new(),
            }],
            source: None,
            origin: PackageOrigin::Stdlib,
            edition,
            features: IndexMap::new(),
            enabled_features: FxHashSet::default(),
            cfg_options: Some(CfgOptions::empty()),
            env: Default::default(),
            out_dir_url: None,
            proc_macro_artifact: None,
        };
        crates.insert(crate_pkg.id.clone(), crate_pkg);
    }

    let mut dependencies: FxHashMap<PackageId, IndexSet<CargoWorkspaceDataDependency>> =
        FxHashMap::default();
    let dep_kinds = vec![DepKindInfo::new(DepKind::Stdlib)];

    for lib_info in STDLIB_CRATES {
        let pkg_id = to_stdlib_id(lib_info.name);
        if !crates.contains_key(&pkg_id) {
            continue;
        }
        for dependency in lib_info.dependencies {
            let dependency_id = to_stdlib_id(dependency);
            if crates.contains_key(&dependency_id) {
                dependencies.entry(pkg_id.clone()).or_default().insert(
                    CargoWorkspaceDataDependency {
                        id: dependency_id,
                        name: None,
                        dep_kinds: dep_kinds.clone(),
                    },
                );
            }
        }
    }

    if crates.is_empty() {
        return None;
    }
    let workspace_data = CargoWorkspaceData {
        packages: crates.into_values().collect(),
        dependencies,
        raw_dependencies: Default::default(),
        workspace_root_url: None,
    };
    Some(StandardLibrary {
        workspace_data,
        is_hardcoded: true,
        is_part_of_cargo_project: false,
    })
}

#[derive(Debug, thiserror::Error)]
enum StdlibFetchError {
    #[error(transparent)]
    Metadata(#[from] CargoMetadataException),
    #[error(transparent)]
    Other(#[from] anyhow::Error),
}

fn fetch_actual_stdlib(
    cargo: &dyn StdlibCargo,
    src_dir: &Utf8Path,
    version: &RustcVersion,
    build_targets: &[String],
    active_toolchain: Option<&str>,
    clean_vendor_dir: bool,
) -> Option<StandardLibrary> {
    let result = StdlibDataFetcher::create(
        cargo,
        src_dir,
        version,
        build_targets,
        active_toolchain,
        clean_vendor_dir,
    )
    .and_then(|fetcher| {
        fetcher
            .map(StdlibDataFetcher::fetch_stdlib_data)
            .transpose()
    });
    match result {
        Ok(stdlib) => stdlib,
        Err(error) => {
            if is_unit_test_mode() {
                // Some tests check error recovery during stdlib fetching
                tracing::warn!("{error:#}");
            } else {
                tracing::error!("{error:#}");
            }
            if !clean_vendor_dir && matches!(error, StdlibFetchError::Metadata(_)) {
                return fetch_actual_stdlib(
                    cargo,
                    src_dir,
                    version,
                    build_targets,
                    active_toolchain,
                    true,
                );
            }
            None
        }
    }
}

/// Builds the stdlib crate graph from `cargo metadata` of the stdlib packages, with the
/// dependencies of the stdlib vendored into a cache directory.
pub struct StdlibDataFetcher<'a> {
    cargo: &'a dyn StdlibCargo,
    src_dir: Utf8PathBuf,
    version: &'a RustcVersion,
    test_package_src_dir: Utf8PathBuf,
    stdlib_dependencies_dir: Utf8PathBuf,
    build_targets: &'a [String],
    active_toolchain: Option<&'a str>,
    workspace_members: Vec<PackageId>,
    visited_packages: FxHashSet<PackageId>,
    all_packages: Vec<CargoMetadataPackage>,
    all_nodes: Vec<CargoMetadataResolveNode>,
}

impl<'a> StdlibDataFetcher<'a> {
    fn create(
        cargo: &'a dyn StdlibCargo,
        src_dir: &Utf8Path,
        version: &'a RustcVersion,
        build_targets: &'a [String],
        active_toolchain: Option<&'a str>,
        clean_vendor_dir: bool,
    ) -> Result<Option<StdlibDataFetcher<'a>>, StdlibFetchError> {
        let Some(test_package_src_dir) = find_package_src_dir(src_dir, TEST) else {
            return Ok(None);
        };
        let Some(stdlib_dependencies_dir) = find_stdlib_dependency_directory(
            cargo,
            src_dir,
            &test_package_src_dir,
            version,
            active_toolchain,
            clean_vendor_dir,
        ) else {
            return Ok(None);
        };
        Ok(Some(StdlibDataFetcher {
            cargo,
            src_dir: src_dir.to_owned(),
            version,
            test_package_src_dir,
            stdlib_dependencies_dir,
            build_targets,
            active_toolchain,
            workspace_members: Vec::new(),
            visited_packages: FxHashSet::default(),
            all_packages: Vec::new(),
            all_nodes: Vec::new(),
        }))
    }

    fn fetch_stdlib_data(mut self) -> Result<StandardLibrary, StdlibFetchError> {
        // The `test` package depends on all other stdlib packages, so collect its metadata
        // first to avoid redundant `cargo metadata` calls
        let test_package_src_dir = self.test_package_src_dir.clone();
        self.collect_package_metadata(&test_package_src_dir)?;

        // Collect the metadata of the packages that are not dependencies of `test`
        for lib_info in STDLIB_CRATES {
            let Some(package_src_dir) = find_package_src_dir(&self.src_dir, lib_info.name) else {
                continue;
            };
            let package_manifest_path = package_src_dir.join(CargoConstants::MANIFEST_FILE);
            let pkg = self
                .all_packages
                .iter()
                .find(|it| it.manifest_path == package_manifest_path.as_str());
            match pkg {
                Some(pkg) => self.workspace_members.push(pkg.id.clone()),
                None => self.collect_package_metadata(&package_src_dir)?,
            }
        }

        let stdlib_metadata_project = CargoMetadataProject {
            packages: self.all_packages,
            resolve: CargoMetadataResolve {
                nodes: self.all_nodes,
            },
            version: 1,
            workspace_members: self.workspace_members,
            workspace_root: self.src_dir.to_string(),
        };
        let mut workspace_data = CargoMetadata::clean(&stdlib_metadata_project, None)?;
        for pkg in &mut workspace_data.packages {
            pkg.origin = if pkg.source.is_none() {
                PackageOrigin::Stdlib
            } else {
                PackageOrigin::StdlibDependency
            };
        }
        Ok(StandardLibrary {
            workspace_data,
            is_hardcoded: false,
            is_part_of_cargo_project: false,
        })
    }

    fn remap_path(&self, path: &str, lib_name: &str, version: &str) -> anyhow::Result<String> {
        let segments: Vec<&str> = Utf8Path::new(path)
            .components()
            .map(|it| it.as_str())
            .collect();
        for (index, file_name) in segments.iter().enumerate().rev() {
            if file_name.starts_with(lib_name) && file_name.ends_with(version) {
                let mut remapped = self.stdlib_dependencies_dir.join(lib_name);
                remapped.extend(&segments[index + 1..]);
                return Ok(remapped.into_string());
            }
        }
        Err(anyhow!("Failed to remap `{path}`"))
    }

    fn walk(
        &mut self,
        project: &CargoMetadataProject,
        id: &PackageId,
        root: bool,
    ) -> anyhow::Result<()> {
        if self.visited_packages.contains(id) {
            return Ok(());
        }
        let stdlib_id = to_stdlib_id(id);
        if root {
            self.workspace_members.push(stdlib_id.clone());
        }
        self.visited_packages.insert(id.clone());

        let pkg = project
            .packages
            .iter()
            .find(|it| it.id == *id)
            .with_context(|| format!("No package `{id}` in `cargo metadata` output"))?;
        let pkg_node = project
            .resolve
            .nodes
            .iter()
            .find(|it| it.id == *id)
            .with_context(|| format!("No resolve node `{id}` in `cargo metadata` output"))?;

        let mut node_deps = Vec::new();
        let mut node_dependencies = Vec::new();
        for dep in pkg_node.deps.iter().flatten() {
            let dep_kinds: Vec<_> = dep
                .dep_kinds
                .iter()
                .flatten()
                .filter(|it| it.kind.is_none())
                .cloned()
                .collect();
            if !dep_kinds.is_empty() {
                node_dependencies.push(to_stdlib_id(&dep.pkg));
                node_deps.push(CargoMetadataDep {
                    pkg: to_stdlib_id(&dep.pkg),
                    name: dep.name.clone(),
                    dep_kinds: Some(dep_kinds),
                });
                self.walk(project, &dep.pkg, false)?;
            }
        }

        self.all_nodes.push(CargoMetadataResolveNode {
            id: stdlib_id.clone(),
            dependencies: node_dependencies,
            deps: Some(node_deps),
            features: pkg_node.features.clone(),
        });

        let (manifest_path, targets) = if pkg.source.is_some() {
            let targets = pkg
                .targets
                .iter()
                .map(|target| {
                    let mut target = target.clone();
                    target.src_path = self.remap_path(&target.src_path, &pkg.name, &pkg.version)?;
                    Ok(target)
                })
                .collect::<anyhow::Result<_>>()?;
            let manifest_path = self.remap_path(&pkg.manifest_path, &pkg.name, &pkg.version)?;
            (manifest_path, targets)
        } else {
            (pkg.manifest_path.clone(), pkg.targets.clone())
        };

        self.all_packages.push(CargoMetadataPackage {
            id: stdlib_id,
            manifest_path,
            targets,
            dependencies: pkg
                .dependencies
                .iter()
                .filter(|it| it.kind.is_none())
                .cloned()
                .collect(),
            ..pkg.clone()
        });
        Ok(())
    }

    fn collect_package_metadata(&mut self, package_dir: &Utf8Path) -> anyhow::Result<()> {
        // Fetching metadata without `Cargo.toml` fails anyway
        if !package_dir.join(CargoConstants::MANIFEST_FILE).exists() {
            tracing::warn!(
                "There isn't `{}` in `{package_dir}` directory",
                CargoConstants::MANIFEST_FILE
            );
            return Ok(());
        }

        let environment = additional_env_variables(self.version);
        let metadata_project = self
            .cargo
            .fetch_metadata(
                package_dir,
                self.build_targets,
                self.active_toolchain,
                &environment,
            )
            .context("Failed to fetch stdlib package info")?;

        let root_package_id = metadata_project
            .workspace_members
            .first()
            .context("`cargo metadata` reported no workspace members")?
            .clone();
        self.walk(&metadata_project, &root_package_id, true)
    }

    pub fn stdlib_vendor_dir(src_dir: &Utf8Path, version: &RustcVersion) -> Option<Utf8PathBuf> {
        let stdlib_hash = stdlib_hash(src_dir, version);
        let dir = RsPathManager::stdlib_dependencies_dir()?
            .join(format!("{}-{stdlib_hash}", version.semver))
            .join("vendor");
        Utf8PathBuf::from_path_buf(dir).ok()
    }
}

fn find_stdlib_dependency_directory(
    cargo: &dyn StdlibCargo,
    src_dir: &Utf8Path,
    test_package_src_dir: &Utf8Path,
    version: &RustcVersion,
    active_toolchain: Option<&str>,
    clean_vendor_dir: bool,
) -> Option<Utf8PathBuf> {
    let stdlib_vendor = StdlibDataFetcher::stdlib_vendor_dir(src_dir, version)?;
    let mut stdlib_vendor_exists = stdlib_vendor.exists();
    if stdlib_vendor_exists && clean_vendor_dir {
        if let Err(error) = fs::remove_dir_all(&stdlib_vendor) {
            tracing::error!("Failed to delete `{stdlib_vendor}`: {error}");
            return None;
        }
        stdlib_vendor_exists = false;
    }

    if !stdlib_vendor_exists {
        // The `test` package depends on all other stdlib packages, so it's enough to vendor
        // only its dependencies
        let environment = additional_env_variables(version);
        if let Err(error) = cargo.vendor_dependencies(
            test_package_src_dir,
            &stdlib_vendor,
            active_toolchain,
            &environment,
        ) {
            tracing::error!("Failed to load stdlib dependencies: {error:#}");
            return None;
        }
    }
    Some(stdlib_vendor)
}

fn stdlib_hash(src_dir: &Utf8Path, version: &RustcVersion) -> HashCode {
    let path_hash = HashCode::compute(src_dir.as_str());
    let version_hash = match &version.commit_hash {
        Some(commit_hash) => HashCode::compute(commit_hash),
        None => HashCode::compute(&version.semver.to_string()),
    };
    HashCode::mix(path_hash, version_hash)
}

fn additional_env_variables(version: &RustcVersion) -> Vec<(&'static str, &'static str)> {
    // Starting from `1.72.0-beta.1`, the stdlib uses the nightly Cargo feature
    // `cargo-features = ["public-dependency"]`
    // (see https://github.com/rust-lang/rust/issues/44663)
    let rustc_1_72_beta = Version::parse("1.72.0-beta").expect("valid version");
    if version.semver >= rustc_1_72_beta {
        vec![(RUSTC_BOOTSTRAP, "1")]
    } else {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use rover_base::openapiext::run_with_enabled_features;
    use serde_json::json;

    use super::*;
    use crate::toolchain::impl_::RustChannel;

    fn create_files(files: &[&str]) -> (tempfile::TempDir, Utf8PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = Utf8PathBuf::from_path_buf(dir.path().canonicalize().unwrap()).unwrap();
        for file in files {
            let path = root.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, "").unwrap();
        }
        (dir, root)
    }

    fn rustc_version() -> RustcVersion {
        RustcVersion::new(
            Version::parse("1.71.0").unwrap(),
            "x86_64-unknown-linux-gnu",
            RustChannel::Stable,
        )
    }

    #[test]
    fn find_src_dir() {
        let (_dir, root) = create_files(&["rust/library/core/src/lib.rs", "other/file"]);
        let library = root.join("rust/library");
        assert_eq!(
            StandardLibrary::find_src_dir(&root.join("rust")),
            Some(library.clone())
        );
        assert_eq!(StandardLibrary::find_src_dir(&library), Some(library));
        assert_eq!(
            StandardLibrary::find_src_dir(&root.join("other")),
            Some(root.join("other"))
        );
        assert_eq!(
            StandardLibrary::find_src_dir(&root.join("other/file")),
            None
        );
        assert_eq!(StandardLibrary::find_in_sysroot(&root), None);
    }

    #[test]
    fn hardcoded_stdlib_manifest_editions() {
        let (_dir, root) = create_files(&[
            "library/core/src/lib.rs",
            "library/std/src/lib.rs",
            "library/alloc/src/lib.rs",
        ]);
        fs::write(
            root.join("library/core/Cargo.toml"),
            "[package]\nname = \"core\"\nedition = \"2024\"\n",
        )
        .unwrap();
        fs::write(
            root.join("library/std/Cargo.toml"),
            "[package]\nname = \"std\"\nedition = \"2015\"\n",
        )
        .unwrap();
        let stdlib =
            StandardLibrary::from_path(None, &root, None, None, &CargoConfig::default(), false)
                .unwrap();
        let editions = |packages: &[CargoWorkspaceDataPackage]| {
            packages
                .iter()
                .map(|it| (it.name.clone(), it.edition, it.targets[0].edition))
                .collect::<Vec<_>>()
        };
        let edition_2021 = Edition::Edition2021;
        let edition_2018 = Edition::Edition2018;
        assert_eq!(
            editions(&stdlib.as_package_data(Some(&rustc_version()))),
            [
                ("core".to_owned(), edition_2021, edition_2021),
                ("std".to_owned(), edition_2018, edition_2018),
                ("alloc".to_owned(), edition_2018, edition_2018),
            ]
        );
        assert!(
            stdlib
                .as_package_data(None)
                .iter()
                .all(|it| it.edition == Edition::Edition2015)
        );
    }

    #[test]
    fn hardcoded_stdlib() {
        let (_dir, root) = create_files(&[
            "lib/rustlib/src/rust/library/core/src/lib.rs",
            "lib/rustlib/src/rust/library/std/src/lib.rs",
            "lib/rustlib/src/rust/library/alloc/lib.rs",
            "lib/rustlib/src/rust/library/libc/README.md",
        ]);
        let sources = StandardLibrary::find_in_sysroot(&root).unwrap();
        let stdlib =
            StandardLibrary::from_path(None, &sources, None, None, &CargoConfig::default(), false)
                .unwrap();
        assert!(stdlib.is_hardcoded);
        assert!(!stdlib.is_part_of_cargo_project);

        let names: Vec<&str> = stdlib.crates().iter().map(|it| it.name.as_str()).collect();
        assert_eq!(names, ["core", "std", "alloc"]);
        let alloc = &stdlib.crates()[2];
        assert_eq!(alloc.id, "(stdlib) alloc");
        assert_eq!(alloc.origin, PackageOrigin::Stdlib);
        assert_eq!(
            alloc.targets[0].crate_root_url,
            VfsPath::new_local(sources.join("library/alloc/lib.rs")).url()
        );

        let std_dependencies: Vec<&str> = stdlib.workspace_data.dependencies["(stdlib) std"]
            .iter()
            .map(|it| it.id.as_str())
            .collect();
        assert_eq!(std_dependencies, ["(stdlib) alloc", "(stdlib) core"]);
        assert!(
            !stdlib
                .workspace_data
                .dependencies
                .contains_key("(stdlib) core")
        );

        let packages = stdlib.as_package_data(Some(&rustc_version()));
        assert!(packages.iter().all(|it| it.edition == Edition::Edition2018));
        assert!(
            packages[0]
                .targets
                .iter()
                .all(|it| it.edition == Edition::Edition2018)
        );
        let packages = stdlib.as_package_data(None);
        assert!(packages.iter().all(|it| it.edition == Edition::Edition2015));

        // Without `cargo`, the actual metadata can't be fetched
        let stdlib = StandardLibrary::from_path(
            None,
            &sources,
            Some(&rustc_version()),
            None,
            &CargoConfig::default(),
            true,
        )
        .unwrap();
        assert!(stdlib.is_hardcoded && stdlib.is_part_of_cargo_project);

        let (_dir, empty) = create_files(&["library/foo/src/lib.rs"]);
        let stdlib =
            StandardLibrary::from_path(None, &empty, None, None, &CargoConfig::default(), false);
        assert_eq!(stdlib, None);
    }

    struct FakeCargo {
        src_dir: Utf8PathBuf,
        fetched: RefCell<Vec<String>>,
        vendored: RefCell<Vec<(Utf8PathBuf, Vec<String>)>>,
    }

    impl FakeCargo {
        fn package(&self, name: &str, dependencies: serde_json::Value) -> serde_json::Value {
            json!({
                "name": name,
                "version": "0.0.0",
                "authors": [],
                "description": null,
                "repository": null,
                "license": null,
                "license_file": null,
                "source": null,
                "id": format!("{name} 0.0.0"),
                "manifest_path": self.src_dir.join(name).join("Cargo.toml"),
                "targets": [{
                    "kind": ["lib"],
                    "crate_types": ["lib"],
                    "name": name,
                    "src_path": self.src_dir.join(name).join("src/lib.rs"),
                    "edition": "2021"
                }],
                "edition": "2021",
                "features": {},
                "dependencies": dependencies
            })
        }

        fn node(name: &str, deps: &[(&str, Option<&str>)]) -> serde_json::Value {
            let deps: Vec<_> = deps
                .iter()
                .map(|(dep, kind)| {
                    json!({
                        "name": dep,
                        "pkg": format!("{dep} 0.0.0"),
                        "dep_kinds": [{"kind": kind, "target": null}]
                    })
                })
                .collect();
            json!({"id": format!("{name} 0.0.0"), "dependencies": [], "deps": deps, "features": []})
        }
    }

    impl StdlibCargo for FakeCargo {
        fn fetch_metadata(
            &self,
            project_directory: &Utf8Path,
            build_targets: &[String],
            toolchain_override: Option<&str>,
            _environment: &[(&str, &str)],
        ) -> anyhow::Result<CargoMetadataProject> {
            assert_eq!(build_targets, ["x86_64-unknown-linux-gnu"]);
            assert_eq!(toolchain_override, Some("nightly"));
            let name = project_directory.file_name().unwrap();
            self.fetched.borrow_mut().push(name.to_owned());
            let raw_dependency = |name: &str, kind: Option<&str>| {
                json!({
                    "name": name,
                    "rename": null,
                    "kind": kind,
                    "target": null,
                    "optional": false,
                    "uses_default_features": true,
                    "features": []
                })
            };
            let json = match name {
                "test" => json!({
                    "packages": [
                        self.package("test", json!([raw_dependency("std", None), raw_dependency("dev", Some("dev"))])),
                        self.package("std", json!([raw_dependency("core", None)])),
                        self.package("core", json!([])),
                        self.package("dev", json!([])),
                    ],
                    "resolve": {"nodes": [
                        FakeCargo::node("test", &[("std", None), ("dev", Some("dev"))]),
                        FakeCargo::node("std", &[("core", None)]),
                        FakeCargo::node("core", &[]),
                        FakeCargo::node("dev", &[]),
                    ]},
                    "version": 1,
                    "workspace_members": ["test 0.0.0"],
                    "workspace_root": self.src_dir.join("test"),
                }),
                "proc_macro" => json!({
                    "packages": [
                        self.package("proc_macro", json!([raw_dependency("std", None)])),
                        self.package("std", json!([raw_dependency("core", None)])),
                        self.package("core", json!([])),
                    ],
                    "resolve": {"nodes": [
                        FakeCargo::node("proc_macro", &[("std", None)]),
                        FakeCargo::node("std", &[("core", None)]),
                        FakeCargo::node("core", &[]),
                    ]},
                    "version": 1,
                    "workspace_members": ["proc_macro 0.0.0"],
                    "workspace_root": self.src_dir.join("proc_macro"),
                }),
                _ => anyhow::bail!("unexpected package `{name}`"),
            };
            Ok(serde_json::from_value(json)?)
        }

        fn vendor_dependencies(
            &self,
            project_directory: &Utf8Path,
            _dst_path: &Utf8Path,
            _toolchain_override: Option<&str>,
            environment: &[(&str, &str)],
        ) -> anyhow::Result<()> {
            let environment = environment
                .iter()
                .map(|(key, value)| format!("{key}={value}"))
                .collect();
            self.vendored
                .borrow_mut()
                .push((project_directory.to_owned(), environment));
            Ok(())
        }
    }

    #[test]
    fn actual_stdlib() {
        if RsPathManager::stdlib_dependencies_dir().is_none() {
            return;
        }
        let (_dir, root) = create_files(&[
            "library/core/Cargo.toml",
            "library/core/src/lib.rs",
            "library/std/Cargo.toml",
            "library/std/src/lib.rs",
            "library/test/Cargo.toml",
            "library/test/src/lib.rs",
            "library/proc_macro/Cargo.toml",
            "library/proc_macro/src/lib.rs",
            "library/dev/Cargo.toml",
            "library/dev/src/lib.rs",
        ]);
        let src_dir = root.join("library");
        let cargo = FakeCargo {
            src_dir: src_dir.clone(),
            fetched: RefCell::default(),
            vendored: RefCell::default(),
        };
        let version = RustcVersion::new(
            Version::parse("1.72.0").unwrap(),
            "x86_64-unknown-linux-gnu",
            RustChannel::Stable,
        );
        let stdlib =
            run_with_enabled_features(&[RsExperiments::FETCH_ACTUAL_STDLIB_METADATA], || {
                StandardLibrary::from_path(
                    Some(&cargo),
                    &root,
                    Some(&version),
                    Some("nightly"),
                    &CargoConfig::default(),
                    false,
                )
            })
            .unwrap();

        assert!(!stdlib.is_hardcoded);
        assert_eq!(*cargo.fetched.borrow(), ["test", "proc_macro"]);
        if let Some((directory, environment)) = cargo.vendored.borrow().first() {
            assert_eq!(*directory, src_dir.join("test"));
            assert_eq!(*environment, ["RUSTC_BOOTSTRAP=1"]);
        }

        let ids: Vec<&str> = stdlib.crates().iter().map(|it| it.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "(stdlib) core 0.0.0",
                "(stdlib) std 0.0.0",
                "(stdlib) test 0.0.0",
                "(stdlib) proc_macro 0.0.0"
            ]
        );
        assert!(
            stdlib
                .crates()
                .iter()
                .all(|it| it.origin == PackageOrigin::Stdlib)
        );
        let dependencies = |id: &str| -> Vec<String> {
            stdlib.workspace_data.dependencies[id]
                .iter()
                .map(|it| it.id.clone())
                .collect()
        };
        assert_eq!(dependencies("(stdlib) test 0.0.0"), ["(stdlib) std 0.0.0"]);
        assert_eq!(
            dependencies("(stdlib) proc_macro 0.0.0"),
            ["(stdlib) std 0.0.0"]
        );
        assert_eq!(dependencies("(stdlib) std 0.0.0"), ["(stdlib) core 0.0.0"]);
        assert_eq!(
            stdlib.workspace_data.raw_dependencies["(stdlib) test 0.0.0"].len(),
            1
        );
    }

    #[test]
    fn remap_path() {
        let version = rustc_version();
        let fetcher = StdlibDataFetcher {
            cargo: &FakeCargo {
                src_dir: Utf8PathBuf::new(),
                fetched: RefCell::default(),
                vendored: RefCell::default(),
            },
            src_dir: Utf8PathBuf::new(),
            version: &version,
            test_package_src_dir: Utf8PathBuf::new(),
            stdlib_dependencies_dir: Utf8PathBuf::from("/vendor"),
            build_targets: &[],
            active_toolchain: None,
            workspace_members: Vec::new(),
            visited_packages: FxHashSet::default(),
            all_packages: Vec::new(),
            all_nodes: Vec::new(),
        };
        assert_eq!(
            fetcher
                .remap_path(
                    "/registry/src/getopts-0.2.21/src/lib.rs",
                    "getopts",
                    "0.2.21"
                )
                .unwrap(),
            "/vendor/getopts/src/lib.rs"
        );
        assert!(
            fetcher
                .remap_path("/registry/src/other/lib.rs", "getopts", "0.2.21")
                .is_err()
        );
        assert_eq!(additional_env_variables(&version), []);
    }
}
