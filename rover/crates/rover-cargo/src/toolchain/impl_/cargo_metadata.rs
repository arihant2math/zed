//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/toolchain/impl/CargoMetadata.kt

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use camino::{Utf8Path, Utf8PathBuf};
use indexmap::{IndexMap, IndexSet};
use rover_base::openapiext::RsPathManager;
use rover_base::stdext::HashCode;
use rover_base::vfs::VfsPath;
use rustc_hash::{FxHashMap, FxHashSet};
use serde::Deserialize;

use crate::cargo::CfgOptions;
use crate::project::workspace::{
    CargoWorkspaceData, CargoWorkspaceDataDependency, CargoWorkspaceDataPackage,
    CargoWorkspaceDataTarget, DepKind, DepKindInfo, Edition, FeatureDep, FeatureName, LibKind,
    LibKinds, PackageId, PackageOrigin, ProcMacroArtifact, TargetKind,
};

use super::{BuildMessages, BuildScriptMessage, CargoMetadataException, CompilerMessage};

/// Conversion of the JSON output of `cargo metadata` into [`CargoWorkspaceData`].
pub struct CargoMetadata;

/// The JSON output of `cargo metadata`. Field names mirror the JSON keys.
///
/// Some information available in JSON is not represented here.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct CargoMetadataProject {
    /// All packages, including dependencies.
    pub packages: Vec<CargoMetadataPackage>,
    /// The graph of dependencies, empty with `--no-deps`.
    #[serde(default, deserialize_with = "null_as_default")]
    pub resolve: CargoMetadataResolve,
    /// The version of the format (currently 1).
    pub version: i32,
    /// Ids of the packages that are members of the Cargo workspace.
    pub workspace_members: Vec<PackageId>,
    /// The path to the workspace root directory.
    pub workspace_root: String,
}

impl CargoMetadataProject {
    pub fn convert_paths(&self, converter: impl Fn(&str) -> String) -> CargoMetadataProject {
        CargoMetadataProject {
            packages: self
                .packages
                .iter()
                .map(|it| it.convert_paths(&converter))
                .collect(),
            workspace_root: converter(&self.workspace_root),
            ..self.clone()
        }
    }

    pub fn replace_paths(&self, replacer: impl Fn(&str) -> String) -> CargoMetadataProject {
        self.convert_paths(replacer)
    }

    /// Fills the dependency graph that `cargo metadata --no-deps` leaves out from the packages
    /// it lists: every package has all its features enabled, like with `--all-features`, and
    /// depends on the listed packages its path dependencies point to.
    pub fn resolve_path_dependencies(&mut self) {
        let package_dirs: FxHashMap<&Utf8Path, &CargoMetadataPackage> = self
            .packages
            .iter()
            .filter_map(|pkg| Some((Utf8Path::new(&pkg.manifest_path).parent()?, pkg)))
            .collect();
        let nodes = self
            .packages
            .iter()
            .map(|pkg| {
                let mut deps: Vec<CargoMetadataDep> = Vec::new();
                for dependency in &pkg.dependencies {
                    let Some(target) = dependency
                        .path
                        .as_deref()
                        .and_then(|path| package_dirs.get(Utf8Path::new(path)))
                    else {
                        continue;
                    };
                    let Some(lib) = target
                        .targets
                        .iter()
                        .find(|it| it.clean_kind() == CargoMetadataTargetKind::Lib)
                    else {
                        continue;
                    };
                    let name = dependency
                        .rename
                        .as_deref()
                        .unwrap_or(&lib.name)
                        .replace('-', "_");
                    let kind = CargoMetadataDepKindInfo {
                        kind: dependency.kind.clone(),
                        target: dependency.target.clone(),
                    };
                    match deps
                        .iter_mut()
                        .find(|it| it.pkg == target.id && it.name.as_deref() == Some(&name))
                    {
                        Some(dep) => dep.dep_kinds.get_or_insert_with(Vec::new).push(kind),
                        None => deps.push(CargoMetadataDep {
                            pkg: target.id.clone(),
                            name: Some(name),
                            dep_kinds: Some(vec![kind]),
                        }),
                    }
                }
                CargoMetadataResolveNode {
                    id: pkg.id.clone(),
                    dependencies: deps.iter().map(|it| it.pkg.clone()).collect(),
                    deps: Some(deps),
                    features: Some(pkg.features.keys().cloned().collect()),
                }
            })
            .collect();
        self.resolve = CargoMetadataResolve { nodes };
    }

    /// The `member/feature` arguments of `--features` that turn on every optional dependency
    /// of the workspace members.
    pub fn optional_dependency_features(&self) -> Vec<String> {
        let mut result: Vec<String> = Vec::new();
        for package in &self.packages {
            if !self.workspace_members.contains(&package.id) {
                continue;
            }
            for dependency in package.dependencies.iter().filter(|it| it.optional) {
                let Some(feature) = package.feature_enabling_dependency(dependency) else {
                    continue;
                };
                let argument = format!("{}/{feature}", package.name);
                if !result.contains(&argument) {
                    result.push(argument);
                }
            }
        }
        result
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct CargoMetadataPackage {
    pub name: String,
    /// SemVer version.
    pub version: String,
    #[serde(default)]
    pub authors: Vec<String>,
    pub description: Option<String>,
    pub repository: Option<String>,
    pub license: Option<String>,
    pub license_file: Option<String>,
    /// Where the package comes from: local file system, crates.io, a git repository.
    ///
    /// `None` for the root package and path dependencies.
    pub source: Option<String>,
    /// A unique id. There may be several packages with the same name, but the triple
    /// (name, version, source) is unique.
    pub id: PackageId,
    /// The path to `Cargo.toml`.
    pub manifest_path: String,
    /// The crates that can be built from this package.
    pub targets: Vec<CargoMetadataTarget>,
    /// `None` for old Cargo versions, which is the same as "2015".
    pub edition: Option<String>,
    /// Features available in this package (excluding optional dependencies). The entry named
    /// "default" defines which features are enabled by default.
    #[serde(default)]
    pub features: IndexMap<FeatureName, Vec<FeatureDep>>,
    /// Dependencies as they are listed in the package `Cargo.toml`, without package resolution
    /// or any additional data.
    #[serde(default)]
    pub dependencies: Vec<CargoMetadataRawDependency>,
}

impl CargoMetadataPackage {
    /// The smallest feature that enables the optional `dependency`. Without namespaced
    /// `dep:` references the dependency has an implicit feature of its own name.
    fn feature_enabling_dependency<'a>(
        &'a self,
        dependency: &'a CargoMetadataRawDependency,
    ) -> Option<&'a str> {
        let name = dependency.rename.as_deref().unwrap_or(&dependency.name);
        let namespaced = format!("dep:{name}");
        let is_namespaced = self
            .features
            .values()
            .any(|deps| deps.contains(&namespaced));
        if !is_namespaced {
            return Some(name);
        }
        self.features
            .iter()
            .filter(|(_, deps)| deps.contains(&namespaced))
            .min_by_key(|(feature, deps)| (feature.as_str() != name, deps.len()))
            .map(|(feature, _)| feature.as_str())
    }

    pub fn convert_paths(&self, converter: impl Fn(&str) -> String) -> CargoMetadataPackage {
        CargoMetadataPackage {
            manifest_path: converter(&self.manifest_path),
            targets: self
                .targets
                .iter()
                .map(|it| it.convert_paths(&converter))
                .collect(),
            ..self.clone()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Deserialize)]
pub struct CargoMetadataRawDependency {
    /// The `package` name (non-normalized) of the dependency.
    pub name: String,
    /// `Some` if renamed. Non-normalized, i.e. can contain `-`.
    pub rename: Option<String>,
    pub kind: Option<String>,
    pub target: Option<String>,
    pub optional: bool,
    pub uses_default_features: bool,
    #[serde(default)]
    pub features: Vec<String>,
    /// The directory of a path dependency.
    #[serde(default)]
    pub path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct CargoMetadataTarget {
    /// Either a singleton list of `bin`, `example`, `test`, `custom-build`, `bench` or
    /// `proc-macro`, or a list of one or more of `lib`, `rlib`, `dylib`, `staticlib`...
    pub kind: Vec<String>,
    pub name: String,
    /// The path to the root module of the crate (aka crate root).
    pub src_path: String,
    /// See [linkage](https://doc.rust-lang.org/reference/linkage.html).
    #[serde(default)]
    pub crate_types: Vec<String>,
    /// `None` for old Cargo versions, which is the same as "2015".
    pub edition: Option<String>,
    /// Whether [documentation examples](https://doc.rust-lang.org/rustdoc/documentation-tests.html)
    /// are tested by default by `cargo test`. Only relevant for libraries; `true` by default.
    ///
    /// See [docs](https://doc.rust-lang.org/cargo/reference/cargo-targets.html#the-doctest-field).
    pub doctest: Option<bool>,
    /// The package features the target needs in order to be built. Only relevant for the
    /// `[[bin]]`, `[[bench]]`, `[[test]]`, and `[[example]]` sections.
    ///
    /// See [docs](https://doc.rust-lang.org/cargo/reference/cargo-targets.html#the-required-features-field).
    #[serde(rename = "required-features")]
    pub required_features: Option<Vec<String>>,
}

impl CargoMetadataTarget {
    pub fn clean_kind(&self) -> CargoMetadataTargetKind {
        match self.kind.as_slice() {
            [kind] if kind == "bin" => CargoMetadataTargetKind::Bin,
            [kind] if kind == "example" => CargoMetadataTargetKind::Example,
            [kind] if kind == "test" => CargoMetadataTargetKind::Test,
            [kind] if kind == "bench" => CargoMetadataTargetKind::Bench,
            [kind] if kind == "proc-macro" => CargoMetadataTargetKind::Lib,
            [kind] if kind == "custom-build" => CargoMetadataTargetKind::CustomBuild,
            kinds if kinds.iter().any(|it| it.ends_with("lib")) => CargoMetadataTargetKind::Lib,
            _ => CargoMetadataTargetKind::Unknown,
        }
    }

    pub fn clean_crate_types(&self) -> Vec<CargoMetadataCrateType> {
        self.crate_types
            .iter()
            .map(|it| match it.as_str() {
                "bin" => CargoMetadataCrateType::Bin,
                "lib" => CargoMetadataCrateType::Lib,
                "dylib" => CargoMetadataCrateType::Dylib,
                "staticlib" => CargoMetadataCrateType::Staticlib,
                "cdylib" => CargoMetadataCrateType::Cdylib,
                "rlib" => CargoMetadataCrateType::Rlib,
                "proc-macro" => CargoMetadataCrateType::ProcMacro,
                _ => CargoMetadataCrateType::Unknown,
            })
            .collect()
    }

    pub fn convert_paths(&self, converter: impl Fn(&str) -> String) -> CargoMetadataTarget {
        CargoMetadataTarget {
            src_path: converter(&self.src_path),
            ..self.clone()
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CargoMetadataTargetKind {
    Lib,
    Bin,
    Test,
    Example,
    Bench,
    CustomBuild,
    Unknown,
}

/// The kind of a generated artifact binary, corresponding to the `--crate-type` compiler
/// option.
///
/// See [linkage](https://doc.rust-lang.org/reference/linkage.html).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CargoMetadataCrateType {
    Bin,
    Lib,
    Dylib,
    Staticlib,
    Cdylib,
    Rlib,
    ProcMacro,
    Unknown,
}

/// A rooted graph of dependencies, represented as an adjacency list.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct CargoMetadataResolve {
    pub nodes: Vec<CargoMetadataResolveNode>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct CargoMetadataResolveNode {
    pub id: PackageId,
    /// Ids of the dependency packages.
    #[serde(default)]
    pub dependencies: Vec<PackageId>,
    /// Dependency info, containing more data than `dependencies`, like custom package names.
    pub deps: Option<Vec<CargoMetadataDep>>,
    /// Enabled features (including optional dependencies).
    pub features: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct CargoMetadataDep {
    /// The id of the dependency package.
    pub pkg: PackageId,
    /// The name of the dependency in code (the `extern crate` name).
    pub name: Option<String>,
    /// Distinguishes `[dependencies]`, `[dev-dependencies]` and `[build-dependencies]`. It's
    /// a list because a dependency can be used in several sections. `None` on old Cargo only.
    pub dep_kinds: Option<Vec<CargoMetadataDepKindInfo>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Deserialize)]
pub struct CargoMetadataDepKindInfo {
    pub kind: Option<String>,
    pub target: Option<String>,
}

impl CargoMetadataDepKindInfo {
    pub fn clean(&self) -> DepKindInfo {
        let kind = match self.kind.as_deref() {
            Some("dev") => DepKind::Development,
            Some("build") => DepKind::Build,
            _ => DepKind::Normal,
        };
        DepKindInfo {
            kind,
            target: self.target.clone(),
        }
    }
}

const DYNAMIC_LIBRARY_EXTENSIONS: [&str; 3] = [".dll", ".so", ".dylib"];

impl CargoMetadata {
    pub fn clean(
        project: &CargoMetadataProject,
        build_messages: Option<&BuildMessages>,
    ) -> Result<CargoWorkspaceData, CargoMetadataException> {
        let workspace_root = Utf8Path::new(&project.workspace_root);
        if !workspace_root.exists() {
            return Err(CargoMetadataException(format!(
                "`cargo metadata` reported a workspace path which does not exist at `{}`",
                project.workspace_root
            )));
        }

        let members: FxHashSet<&str> = project
            .workspace_members
            .iter()
            .map(String::as_str)
            .collect();
        let package_id_to_node: FxHashMap<&str, &CargoMetadataResolveNode> = project
            .resolve
            .nodes
            .iter()
            .map(|node| (node.id.as_str(), node))
            .collect();

        let packages = project
            .packages
            .iter()
            .map(|pkg| {
                // `resolve` contains all enabled features of each package
                let resolve_node = package_id_to_node.get(pkg.id.as_str());
                if resolve_node.is_none() {
                    tracing::error!(
                        "Could not find package with `id` '{}' in `resolve` section of the `cargo metadata` output.",
                        pkg.id
                    );
                }
                let enabled_features = resolve_node
                    .and_then(|node| node.features.as_ref())
                    .into_iter()
                    .flatten()
                    .cloned()
                    .collect();
                let pkg_build_messages = build_messages.map_or(&[][..], |it| it.get(&pkg.id));
                clean_package(
                    pkg,
                    members.contains(pkg.id.as_str()),
                    enabled_features,
                    pkg_build_messages,
                )
            })
            .collect::<Result<_, _>>()?;

        let dependencies = project
            .resolve
            .nodes
            .iter()
            .map(|node| {
                let dependency_set: IndexSet<CargoWorkspaceDataDependency> = match &node.deps {
                    Some(deps) => deps
                        .iter()
                        .map(|dep| {
                            let dep_kinds = match &dep.dep_kinds {
                                Some(dep_kinds) => dep_kinds.iter().map(|it| it.clean()).collect(),
                                None => vec![DepKindInfo::new(DepKind::Unclassified)],
                            };
                            CargoWorkspaceDataDependency {
                                id: dep.pkg.clone(),
                                name: dep.name.clone(),
                                dep_kinds,
                            }
                        })
                        .collect(),
                    None => node
                        .dependencies
                        .iter()
                        .map(|id| CargoWorkspaceDataDependency::new(id.clone()))
                        .collect(),
                };
                (node.id.clone(), dependency_set)
            })
            .collect();

        let raw_dependencies = project
            .packages
            .iter()
            .map(|pkg| (pkg.id.clone(), pkg.dependencies.clone()))
            .collect();

        Ok(CargoWorkspaceData {
            packages,
            dependencies,
            raw_dependencies,
            workspace_root_url: Some(VfsPath::new_local(workspace_root).url()),
        })
    }
}

fn null_as_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

/// Returns the canonical form of `path` unless the path belongs to a workspace member.
fn existing_path(path: &Utf8Path, is_workspace_member: bool) -> Option<Utf8PathBuf> {
    if !path.exists() {
        return None;
    }
    if is_workspace_member {
        Some(path.to_owned())
    } else {
        path.canonicalize_utf8().ok()
    }
}

fn clean_package(
    pkg: &CargoMetadataPackage,
    is_workspace_member: bool,
    enabled_features: FxHashSet<String>,
    build_messages: &[CompilerMessage],
) -> Result<CargoWorkspaceDataPackage, CargoMetadataException> {
    let manifest_path = Utf8Path::new(&pkg.manifest_path);
    let root_path = manifest_path.parent().unwrap_or(Utf8Path::new(""));
    let root = existing_path(root_path, is_workspace_member).ok_or_else(|| {
        CargoMetadataException(format!(
            "`cargo metadata` reported a package which does not exist at `{}`",
            pkg.manifest_path
        ))
    })?;

    let mut features = pkg.features.clone();

    // Before Cargo 1.60.0, optional dependencies are implicitly features without being
    // reported as such
    let all_feature_dependencies: FxHashSet<&str> = pkg
        .features
        .values()
        .flatten()
        .map(String::as_str)
        .collect();
    for dependency in &pkg.dependencies {
        let feature_name = dependency.rename.as_ref().unwrap_or(&dependency.name);
        if dependency.optional && !features.contains_key(feature_name) {
            let dep_feature_name = format!("dep:{feature_name}");
            if !all_feature_dependencies.contains(dep_feature_name.as_str()) {
                features.insert(feature_name.clone(), vec![dep_feature_name]);
            }
        }
    }

    let build_script_message: Option<&BuildScriptMessage> =
        build_messages.iter().find_map(|message| match message {
            CompilerMessage::BuildScript(message) => Some(message),
            CompilerMessage::CompilerArtifact(_) => None,
        });
    let proc_macro_artifact = get_proc_macro_artifact(build_messages);

    let cfg_options = build_script_message.map(|message| CfgOptions::parse(&message.cfgs));

    let semver = semver::Version::parse(&pkg.version).ok();

    // https://doc.rust-lang.org/cargo/reference/environment-variables.html#environment-variables-cargo-sets-for-crates
    let mut env: FxHashMap<String, String> = build_script_message
        .into_iter()
        .flat_map(|message| &message.env)
        .filter_map(|entry| match entry.as_slice() {
            [key, value] => Some((key.clone(), value.clone())),
            _ => None,
        })
        .collect();
    let version_part =
        |part: fn(&semver::Version) -> String| semver.as_ref().map(part).unwrap_or_default();
    env.extend(
        [
            ("CARGO_MANIFEST_DIR", root_path.to_string()),
            ("CARGO", "cargo".to_owned()),
            ("CARGO_PKG_VERSION", pkg.version.clone()),
            (
                "CARGO_PKG_VERSION_MAJOR",
                version_part(|it| it.major.to_string()),
            ),
            (
                "CARGO_PKG_VERSION_MINOR",
                version_part(|it| it.minor.to_string()),
            ),
            (
                "CARGO_PKG_VERSION_PATCH",
                version_part(|it| it.patch.to_string()),
            ),
            (
                "CARGO_PKG_VERSION_PRE",
                version_part(|it| it.pre.to_string()),
            ),
            ("CARGO_PKG_AUTHORS", pkg.authors.join(";")),
            ("CARGO_PKG_NAME", pkg.name.clone()),
            (
                "CARGO_PKG_DESCRIPTION",
                pkg.description.clone().unwrap_or_default(),
            ),
            (
                "CARGO_PKG_REPOSITORY",
                pkg.repository.clone().unwrap_or_default(),
            ),
            ("CARGO_PKG_LICENSE", pkg.license.clone().unwrap_or_default()),
            (
                "CARGO_PKG_LICENSE_FILE",
                pkg.license_file.clone().unwrap_or_default(),
            ),
            ("CARGO_CRATE_NAME", pkg.name.replace('-', "_")),
        ]
        .map(|(key, value)| (key.to_owned(), value)),
    );

    let out_dir = build_script_message
        .and_then(|message| message.out_dir.as_deref())
        .and_then(|out_dir| existing_path(Utf8Path::new(out_dir), is_workspace_member));

    Ok(CargoWorkspaceDataPackage {
        id: pkg.id.clone(),
        content_root_url: VfsPath::new_local(&root).url(),
        name: pkg.name.clone(),
        version: pkg.version.clone(),
        targets: pkg
            .targets
            .iter()
            .filter_map(|target| clean_target(target, &root, is_workspace_member))
            .collect(),
        source: pkg.source.clone(),
        origin: if is_workspace_member {
            PackageOrigin::Workspace
        } else {
            PackageOrigin::Dependency
        },
        edition: clean_edition(pkg.edition.as_deref()),
        features,
        enabled_features,
        cfg_options,
        env,
        out_dir_url: out_dir.map(|it| VfsPath::new_local(it).url()),
        proc_macro_artifact,
    })
}

fn get_proc_macro_artifact(build_messages: &[CompilerMessage]) -> Option<ProcMacroArtifact> {
    let proc_macro_artifact_path = build_messages
        .iter()
        .filter_map(|message| match message {
            CompilerMessage::CompilerArtifact(message) => Some(message),
            CompilerMessage::BuildScript(_) => None,
        })
        .filter(|message| {
            message.target.kind.iter().any(|it| it == "proc-macro")
                && message
                    .target
                    .crate_types
                    .iter()
                    .any(|it| it == "proc-macro")
        })
        .flat_map(|message| &message.filenames)
        .find(|file| {
            DYNAMIC_LIBRARY_EXTENSIONS
                .iter()
                .any(|extension| file.ends_with(extension))
        })?;

    let origin_path = Path::new(proc_macro_artifact_path);
    let hash = match HashCode::of_file(origin_path) {
        Ok(hash) => hash,
        Err(error) => {
            tracing::warn!("Failed to hash `{}`: {error}", origin_path.display());
            return None;
        }
    };
    let path = copy_proc_macro_artifact_to_temp_dir(origin_path, hash);
    Some(ProcMacroArtifact { path, hash })
}

/// Copies the artifact to a temporary directory so that the user can overwrite or delete the
/// original artifact.
fn copy_proc_macro_artifact_to_temp_dir(origin_path: &Path, hash: HashCode) -> PathBuf {
    // Several projects may want to write the same files simultaneously
    static LOCK: Mutex<()> = Mutex::new(());
    let _guard = LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());

    let copy = || -> io::Result<PathBuf> {
        let temp = RsPathManager::temp_plugin_dir_in_system().join("proc_macros");
        fs::create_dir_all(&temp)?;
        let filename = origin_path
            .file_name()
            .map(|it| it.to_string_lossy().into_owned())
            .unwrap_or_default();
        let extension = filename
            .rsplit_once('.')
            .map_or("", |(_, extension)| extension);
        let target_path = temp.join(format!("{filename}.{hash}.{extension}"));
        let is_up_to_date = target_path.exists()
            && fs::metadata(origin_path)?.len() == fs::metadata(&target_path)?.len();
        if !is_up_to_date {
            fs::copy(origin_path, &target_path)?;
        }
        Ok(target_path)
    };
    copy().unwrap_or_else(|error| {
        tracing::warn!(
            "Failed to copy proc macro artifact `{}`: {error}",
            origin_path.display()
        );
        origin_path.to_owned()
    })
}

fn clean_target(
    target: &CargoMetadataTarget,
    root: &Utf8Path,
    is_workspace_member: bool,
) -> Option<CargoWorkspaceDataTarget> {
    let main_file = existing_path(&root.join(&target.src_path), is_workspace_member)?;
    Some(CargoWorkspaceDataTarget {
        crate_root_url: VfsPath::new_local(main_file).url(),
        name: target.name.clone(),
        kind: make_target_kind(target.clean_kind(), &target.clean_crate_types()),
        edition: clean_edition(target.edition.as_deref()),
        doctest: target.doctest.unwrap_or(true),
        required_features: target.required_features.clone().unwrap_or_default(),
    })
}

fn make_target_kind(
    target: CargoMetadataTargetKind,
    crate_types: &[CargoMetadataCrateType],
) -> TargetKind {
    match target {
        CargoMetadataTargetKind::Lib => TargetKind::Lib(to_lib_kinds(crate_types)),
        CargoMetadataTargetKind::Bin => TargetKind::Bin,
        CargoMetadataTargetKind::Test => TargetKind::Test,
        CargoMetadataTargetKind::Example => {
            if crate_types.contains(&CargoMetadataCrateType::Bin) {
                TargetKind::ExampleBin
            } else {
                TargetKind::ExampleLib(to_lib_kinds(crate_types))
            }
        }
        CargoMetadataTargetKind::Bench => TargetKind::Bench,
        CargoMetadataTargetKind::CustomBuild => TargetKind::CustomBuild,
        CargoMetadataTargetKind::Unknown => TargetKind::Unknown,
    }
}

fn to_lib_kinds(crate_types: &[CargoMetadataCrateType]) -> LibKinds {
    crate_types
        .iter()
        .map(|it| match it {
            CargoMetadataCrateType::Lib => LibKind::Lib,
            CargoMetadataCrateType::Dylib => LibKind::Dylib,
            CargoMetadataCrateType::Staticlib => LibKind::Staticlib,
            CargoMetadataCrateType::Cdylib => LibKind::Cdylib,
            CargoMetadataCrateType::Rlib => LibKind::Rlib,
            CargoMetadataCrateType::ProcMacro => LibKind::ProcMacro,
            CargoMetadataCrateType::Bin | CargoMetadataCrateType::Unknown => LibKind::Unknown,
        })
        .collect()
}

/// The edition of a package or target; Cargo defaults to 2015 when the manifest declares none.
fn clean_edition(edition: Option<&str>) -> Edition {
    edition
        .and_then(Edition::from_presentation)
        .unwrap_or(Edition::Edition2015)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::cargo::CargoConfig;
    use crate::project::workspace::CargoWorkspace;

    struct Fixture {
        _dir: tempfile::TempDir,
        root: Utf8PathBuf,
    }

    impl Fixture {
        fn new(files: &[&str]) -> Fixture {
            let dir = tempfile::tempdir().unwrap();
            let root = Utf8PathBuf::from_path_buf(dir.path().canonicalize().unwrap()).unwrap();
            for file in files {
                let path = root.join(file);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(&path, "").unwrap();
            }
            Fixture { _dir: dir, root }
        }

        fn path(&self, relative: &str) -> String {
            self.root.join(relative).into_string()
        }

        fn url(&self, relative: &str) -> String {
            VfsPath::new_local(self.root.join(relative)).url()
        }
    }

    const WS_ID: &str = "ws 0.1.0-alpha.1 (path+file:///ws)";
    const DEP_ID: &str = "dep 1.2.3 (registry+https://github.com/rust-lang/crates.io-index)";

    fn metadata(fixture: &Fixture) -> CargoMetadataProject {
        let json = json!({
            "packages": [
                {
                    "name": "ws",
                    "version": "0.1.0-alpha.1",
                    "authors": ["A", "B"],
                    "description": "Workspace",
                    "repository": null,
                    "license": "MIT",
                    "license_file": null,
                    "source": null,
                    "id": WS_ID,
                    "manifest_path": fixture.path("ws/Cargo.toml"),
                    "targets": [
                        {
                            "kind": ["bin"],
                            "crate_types": ["bin"],
                            "name": "ws",
                            "src_path": fixture.path("ws/src/main.rs"),
                            "edition": "2021",
                            "doctest": false,
                            "test": true
                        },
                        {
                            "kind": ["lib"],
                            "crate_types": ["lib"],
                            "name": "ws",
                            "src_path": "src/lib.rs",
                            "edition": "2018",
                            "required-features": ["x"]
                        },
                        {
                            "kind": ["example"],
                            "crate_types": ["cdylib"],
                            "name": "ex",
                            "src_path": fixture.path("ws/examples/ex.rs"),
                            "edition": "2015"
                        },
                        {
                            "kind": ["test"],
                            "crate_types": ["bin"],
                            "name": "missing",
                            "src_path": fixture.path("ws/tests/missing.rs"),
                            "edition": "2021"
                        }
                    ],
                    "edition": "2021",
                    "features": {"default": ["x"], "x": []},
                    "dependencies": [
                        {
                            "name": "dep",
                            "rename": "my-dep",
                            "kind": null,
                            "target": null,
                            "optional": true,
                            "uses_default_features": false,
                            "features": ["f"],
                            "req": "^1.2"
                        }
                    ],
                    "metadata": null
                },
                {
                    "name": "dep",
                    "version": "1.2.3",
                    "authors": [],
                    "description": null,
                    "repository": null,
                    "license": null,
                    "license_file": null,
                    "source": "registry+https://github.com/rust-lang/crates.io-index",
                    "id": DEP_ID,
                    "manifest_path": fixture.path("registry/dep-1.2.3/Cargo.toml"),
                    "targets": [
                        {
                            "kind": ["proc-macro"],
                            "crate_types": ["proc-macro"],
                            "name": "dep",
                            "src_path": fixture.path("registry/dep-1.2.3/src/lib.rs"),
                            "edition": null
                        }
                    ],
                    "edition": "2015",
                    "features": {"f": []},
                    "dependencies": []
                }
            ],
            "resolve": {
                "nodes": [
                    {
                        "id": WS_ID,
                        "dependencies": [DEP_ID],
                        "deps": [
                            {
                                "name": "my_dep",
                                "pkg": DEP_ID,
                                "dep_kinds": [{"kind": null, "target": null}, {"kind": "build", "target": "cfg(unix)"}]
                            }
                        ],
                        "features": ["default", "x"]
                    },
                    {"id": DEP_ID, "dependencies": [], "features": null}
                ],
                "root": WS_ID
            },
            "version": 1,
            "workspace_members": [WS_ID],
            "workspace_root": fixture.path("ws"),
            "target_directory": fixture.path("ws/target")
        });
        serde_json::from_value(json).unwrap()
    }

    fn fixture() -> Fixture {
        Fixture::new(&[
            "ws/Cargo.toml",
            "ws/src/main.rs",
            "ws/src/lib.rs",
            "ws/examples/ex.rs",
            "ws/target/out/.keep",
            "ws/target/debug/libdep.so",
            "registry/dep-1.2.3/Cargo.toml",
            "registry/dep-1.2.3/src/lib.rs",
        ])
    }

    #[test]
    fn clean_metadata() {
        let fixture = fixture();
        let data = CargoMetadata::clean(&metadata(&fixture), None).unwrap();
        assert_eq!(data.workspace_root_url, Some(fixture.url("ws")));
        assert_eq!(data.packages.len(), 2);

        let ws = &data.packages[0];
        assert_eq!(ws.origin, PackageOrigin::Workspace);
        assert_eq!(ws.content_root_url, fixture.url("ws"));
        assert_eq!(ws.edition, Edition::Edition2021);
        assert_eq!(ws.cfg_options, None);
        assert_eq!(ws.out_dir_url, None);
        assert_eq!(
            ws.enabled_features,
            FxHashSet::from_iter(["default".to_owned(), "x".to_owned()])
        );
        // An optional dependency is an implicit feature
        assert_eq!(
            ws.features.get("my-dep"),
            Some(&vec!["dep:my-dep".to_owned()])
        );
        assert_eq!(ws.features.len(), 3);

        let targets = &ws.targets;
        assert_eq!(targets.len(), 3);
        assert_eq!(targets[0].kind, TargetKind::Bin);
        assert_eq!(targets[0].crate_root_url, fixture.url("ws/src/main.rs"));
        assert!(!targets[0].doctest);
        assert_eq!(
            targets[1].kind,
            TargetKind::Lib(LibKinds::of(&[LibKind::Lib]))
        );
        assert_eq!(targets[1].crate_root_url, fixture.url("ws/src/lib.rs"));
        assert_eq!(targets[1].edition, Edition::Edition2018);
        assert!(targets[1].doctest);
        assert_eq!(targets[1].required_features, ["x"]);
        assert_eq!(
            targets[2].kind,
            TargetKind::ExampleLib(LibKinds::of(&[LibKind::Cdylib]))
        );
        assert_eq!(targets[2].edition, Edition::Edition2015);

        let env = &ws.env;
        assert_eq!(env["CARGO_MANIFEST_DIR"], fixture.path("ws"));
        assert_eq!(env["CARGO_PKG_VERSION"], "0.1.0-alpha.1");
        assert_eq!(env["CARGO_PKG_VERSION_MAJOR"], "0");
        assert_eq!(env["CARGO_PKG_VERSION_MINOR"], "1");
        assert_eq!(env["CARGO_PKG_VERSION_PATCH"], "0");
        assert_eq!(env["CARGO_PKG_VERSION_PRE"], "alpha.1");
        assert_eq!(env["CARGO_PKG_AUTHORS"], "A;B");
        assert_eq!(env["CARGO_PKG_DESCRIPTION"], "Workspace");
        assert_eq!(env["CARGO_PKG_REPOSITORY"], "");
        assert_eq!(env["CARGO_PKG_LICENSE"], "MIT");
        assert_eq!(env["CARGO_CRATE_NAME"], "ws");

        let dep = &data.packages[1];
        assert_eq!(dep.origin, PackageOrigin::Dependency);
        assert_eq!(dep.edition, Edition::Edition2015);
        assert!(dep.enabled_features.is_empty());
        assert_eq!(
            dep.targets[0].kind,
            TargetKind::Lib(LibKinds::of(&[LibKind::ProcMacro]))
        );

        let ws_dependencies: Vec<_> = data.dependencies[WS_ID].iter().collect();
        assert_eq!(
            ws_dependencies,
            [&CargoWorkspaceDataDependency {
                id: DEP_ID.to_owned(),
                name: Some("my_dep".to_owned()),
                dep_kinds: vec![
                    DepKindInfo::new(DepKind::Normal),
                    DepKindInfo {
                        kind: DepKind::Build,
                        target: Some("cfg(unix)".to_owned()),
                    },
                ],
            }]
        );
        assert!(data.dependencies[DEP_ID].is_empty());
        assert_eq!(
            data.raw_dependencies[WS_ID][0].rename.as_deref(),
            Some("my-dep")
        );

        let workspace = CargoWorkspace::deserialize(
            fixture.root.join("ws/Cargo.toml"),
            &data,
            CfgOptions::default(),
            CargoConfig::default(),
        );
        let ws = workspace.find_package_by_id(WS_ID).unwrap();
        let dependency = ws.dependencies().next().unwrap();
        assert_eq!(dependency.name(), "my_dep");
        assert_eq!(dependency.cargo_feature_dependency_package_name(), "my-dep");
        assert!(dependency.is_optional());
        assert!(!dependency.are_default_features_enabled());
        assert_eq!(
            dependency.required_features(),
            &FxHashSet::from_iter(["f".to_owned()])
        );
        let target = workspace
            .find_target_by_crate_root(&VfsPath::new_local(fixture.root.join("ws/src/lib.rs")))
            .unwrap();
        assert_eq!(target.pkg(), &ws);
    }

    #[test]
    fn clean_with_build_messages() {
        let fixture = fixture();
        let build_script = CompilerMessage::from_json(&json!({
            "reason": "build-script-executed",
            "package_id": WS_ID,
            "cfgs": ["has_foo", "foo=\"bar\""],
            "env": [["FOO", "1"], ["CARGO_PKG_NAME", "overridden"], ["BROKEN"]],
            "out_dir": fixture.path("ws/target/out")
        }))
        .unwrap();
        let artifact = CompilerMessage::from_json(&json!({
            "reason": "compiler-artifact",
            "package_id": DEP_ID,
            "target": {
                "kind": ["proc-macro"],
                "crate_types": ["proc-macro"],
                "name": "dep",
                "src_path": fixture.path("registry/dep-1.2.3/src/lib.rs")
            },
            "profile": {"test": false},
            "filenames": [fixture.path("ws/target/debug/libdep.so")],
            "executable": null
        }))
        .unwrap();
        let build_messages = BuildMessages::new(
            FxHashMap::from_iter([
                (WS_ID.to_owned(), vec![build_script]),
                (DEP_ID.to_owned(), vec![artifact]),
            ]),
            true,
        );

        let data = CargoMetadata::clean(&metadata(&fixture), Some(&build_messages)).unwrap();
        let ws = &data.packages[0];
        let cfg_options = ws.cfg_options.as_ref().unwrap();
        assert!(cfg_options.is_name_enabled("has_foo"));
        assert!(cfg_options.is_name_value_enabled("foo", "bar"));
        assert_eq!(ws.env["FOO"], "1");
        assert_eq!(ws.env["CARGO_PKG_NAME"], "ws");
        assert!(!ws.env.contains_key("BROKEN"));
        assert_eq!(ws.out_dir_url, Some(fixture.url("ws/target/out")));

        let artifact = data.packages[1].proc_macro_artifact.as_ref().unwrap();
        assert_eq!(artifact.hash, HashCode::compute(""));
        assert!(artifact.path.exists());
    }

    #[test]
    fn missing_package_root() {
        let fixture = Fixture::new(&["ws/Cargo.toml", "ws/src/main.rs"]);
        let error = CargoMetadata::clean(&metadata(&fixture), None).unwrap_err();
        assert!(error.0.contains("registry/dep-1.2.3/Cargo.toml"), "{error}");

        let mut project = metadata(&fixture);
        project.workspace_root = fixture.path("missing");
        assert!(CargoMetadata::clean(&project, None).is_err());
    }

    #[test]
    fn convert_paths() {
        let fixture = fixture();
        let project =
            metadata(&fixture).replace_paths(|path| path.replace(fixture.root.as_str(), "/remote"));
        assert_eq!(project.workspace_root, "/remote/ws");
        assert_eq!(project.packages[0].manifest_path, "/remote/ws/Cargo.toml");
        assert_eq!(
            project.packages[0].targets[0].src_path,
            "/remote/ws/src/main.rs"
        );
        assert_eq!(project.packages[0].targets[1].src_path, "src/lib.rs");
    }

    #[test]
    fn target_kinds() {
        let target = |kind: &[&str]| CargoMetadataTarget {
            kind: kind.iter().map(|it| it.to_string()).collect(),
            name: "t".to_owned(),
            src_path: "src/lib.rs".to_owned(),
            crate_types: vec!["rlib".to_owned(), "weird".to_owned()],
            edition: None,
            doctest: None,
            required_features: None,
        };
        assert_eq!(
            target(&["custom-build"]).clean_kind(),
            CargoMetadataTargetKind::CustomBuild
        );
        assert_eq!(
            target(&["bench"]).clean_kind(),
            CargoMetadataTargetKind::Bench
        );
        assert_eq!(
            target(&["rlib", "dylib"]).clean_kind(),
            CargoMetadataTargetKind::Lib
        );
        assert_eq!(
            target(&["bin", "test"]).clean_kind(),
            CargoMetadataTargetKind::Unknown
        );
        assert_eq!(
            to_lib_kinds(&target(&["lib"]).clean_crate_types()),
            LibKinds::of(&[LibKind::Rlib, LibKind::Unknown])
        );
    }

    #[test]
    fn optional_dependency_features() {
        let fixture = fixture();
        let mut project = metadata(&fixture);
        assert_eq!(project.optional_dependency_features(), ["ws/my-dep"]);

        let dependency = |name: &str, optional: bool| CargoMetadataRawDependency {
            name: name.to_owned(),
            rename: None,
            kind: None,
            target: None,
            optional,
            uses_default_features: true,
            features: Vec::new(),
            path: None,
        };
        let ws = &mut project.packages[0];
        ws.dependencies.extend([
            dependency("serde", true),
            dependency("derive_more", true),
            dependency("tokio", false),
        ]);
        ws.features.extend([
            (
                "full".to_owned(),
                vec!["dep:serde".to_owned(), "x".to_owned()],
            ),
            ("serde".to_owned(), vec!["dep:serde".to_owned()]),
            (
                "more".to_owned(),
                vec!["dep:derive_more".to_owned(), "x".to_owned()],
            ),
            ("derive".to_owned(), vec!["dep:derive_more".to_owned()]),
            ("my-dep".to_owned(), vec!["dep:my-dep".to_owned()]),
        ]);
        // Dependencies are not workspace members, so their optional dependencies are skipped
        project.packages[1]
            .dependencies
            .push(dependency("log", true));
        assert_eq!(
            project.optional_dependency_features(),
            ["ws/my-dep", "ws/serde", "ws/derive"]
        );
    }

    #[test]
    fn clean_edition_of_every_edition() {
        assert_eq!(clean_edition(None), Edition::Edition2015);
        assert_eq!(clean_edition(Some("2015")), Edition::Edition2015);
        assert_eq!(clean_edition(Some("2018")), Edition::Edition2018);
        assert_eq!(clean_edition(Some("2021")), Edition::Edition2021);
        assert_eq!(clean_edition(Some("2024")), Edition::Edition2024);
        assert_eq!(clean_edition(Some("2027")), Edition::LATEST);
        assert_eq!(clean_edition(Some("2016")), Edition::Edition2015);
        assert_eq!(clean_edition(Some("next")), Edition::Edition2015);
    }

    /// `cargo metadata --no-deps` of a package with a path dependency on a workspace member,
    /// a dev-dependency on the same member and a registry dependency.
    #[test]
    fn resolve_path_dependencies_without_resolve() {
        let fixture = Fixture::new(&[
            "app/Cargo.toml",
            "app/src/lib.rs",
            "app/util/Cargo.toml",
            "app/util/src/lib.rs",
        ]);
        let package = |name: &str, dir: &str, dependencies: serde_json::Value| {
            json!({
                "name": name,
                "version": "0.1.0",
                "source": null,
                "description": null,
                "repository": null,
                "license": null,
                "license_file": null,
                "id": format!("path+file://{}#{name}@0.1.0", fixture.path(dir)),
                "manifest_path": fixture.path(&format!("{dir}/Cargo.toml")),
                "targets": [{
                    "kind": ["lib"],
                    "crate_types": ["lib"],
                    "name": name,
                    "src_path": fixture.path(&format!("{dir}/src/lib.rs")),
                    "edition": "2021"
                }],
                "edition": "2021",
                "features": {"default": ["fast"], "fast": []},
                "dependencies": dependencies
            })
        };
        let dependency = |name: &str, kind: Option<&str>, path: Option<String>| {
            json!({
                "name": name, "rename": null, "kind": kind, "target": null, "optional": false,
                "uses_default_features": true, "features": [], "path": path
            })
        };
        let json = json!({
            "packages": [
                package("app", "app", json!([
                    dependency("util-old-name", None, Some(fixture.path("app/util"))),
                    dependency("util-old-name", Some("dev"), Some(fixture.path("app/util"))),
                    dependency("serde", None, None),
                ])),
                package("my-util", "app/util", json!([])),
            ],
            "resolve": null,
            "version": 1,
            "workspace_members": [],
            "workspace_root": fixture.path("app")
        });
        let mut project: CargoMetadataProject = serde_json::from_value(json).unwrap();
        assert!(project.resolve.nodes.is_empty());
        project.resolve_path_dependencies();
        let data = CargoMetadata::clean(&project, None).unwrap();
        let app = &data.packages[0];
        assert_eq!(
            app.enabled_features,
            FxHashSet::from_iter(["default".to_owned(), "fast".to_owned()])
        );
        let dependencies: Vec<_> = data.dependencies[&app.id].iter().collect();
        assert_eq!(
            dependencies,
            [&CargoWorkspaceDataDependency {
                id: data.packages[1].id.clone(),
                name: Some("my_util".to_owned()),
                dep_kinds: vec![
                    DepKindInfo::new(DepKind::Normal),
                    DepKindInfo::new(DepKind::Development),
                ],
            }]
        );
        assert!(data.dependencies[&data.packages[1].id].is_empty());
    }
}
