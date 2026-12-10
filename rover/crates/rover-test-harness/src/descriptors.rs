//! Ported from intellij-rust: src/test/kotlin/org/rust/RustProjectDescriptors.kt
//! Ported from intellij-rust: src/test/kotlin/org/rust/ProjectDescriptor.kt

use std::path::PathBuf;
use std::sync::Arc;

use camino::{Utf8Path, Utf8PathBuf};
use indexmap::{IndexMap, IndexSet};
use rover_base::stdext::HashCode;
use rover_base::vfs::VfsPath;
use rover_cargo::cargo::{CargoConfig, CfgOptions};
use rover_cargo::project::model::RustcInfo;
use rover_cargo::project::model::impl_::default_edition_for_tests;
use rover_cargo::project::workspace::{
    CargoWorkspace, CargoWorkspaceData, CargoWorkspaceDataDependency, CargoWorkspaceDataPackage,
    CargoWorkspaceDataTarget, DepKind, DepKindInfo, FeatureActivation, LibKind, LibKinds,
    PackageId, PackageOrigin, ProcMacroArtifact, TargetKind,
};
use rustc_hash::{FxHashMap, FxHashSet};

use crate::stdlib_cache::{
    PrebuiltStdlib, prebuilt_actual_stdlib, prebuilt_custom_stdlib, prebuilt_stdlib,
    proc_macro_package, proc_macro_skip_reason, test_toolchain,
};

/// The project a test runs in, the `RustProjectDescriptors` objects selected with
/// `@ProjectDescriptor`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub enum ProjectDescriptor {
    /// `EmptyDescriptor`: no Cargo project at all.
    Empty,
    /// `DefaultDescriptor`: a single workspace package with the usual targets.
    #[default]
    Default,
    /// `WithStdlibRustProjectDescriptor`.
    WithStdlib,
    /// `WithActualStdlibRustProjectDescriptor`: the stdlib crate graph from `cargo metadata`.
    WithActualStdlib,
    /// `WithStdlibAndDependencyRustProjectDescriptor`.
    WithStdlibAndDependency,
    /// `WithStdlibWithSymlinkRustProjectDescriptor`: the stdlib at `$RUST_SRC_WITH_SYMLINK`.
    WithStdlibWithSymlink,
    /// `WithDependencyRustProjectDescriptor`.
    WithDependency,
    /// `WithProcMacroRustProjectDescriptor`: depends on `testData/test-proc-macros`.
    WithProcMacros,
    /// `WithProcMacroAndDependencyRustProjectDescriptor`.
    WithProcMacroAndDependency,
    /// `WithProcMacroAndStdlibRustProjectDescriptor`.
    WithProcMacroAndStdlib,
    /// `StdlibLikeProjectDescriptor`: the test package has the stdlib origin.
    StdlibLike,
    /// `WithStdlibAndStdlibLikeDependencyRustProjectDescriptor`: workspace dependencies named
    /// `core`, `alloc` and `std` next to the real stdlib.
    WithStdlibAndStdlibLikeDependency,
    /// `WithStdlibLikeDependencyRustProjectDescriptor`, the base of
    /// [`ProjectDescriptor::WithStdlibAndStdlibLikeDependency`].
    StdlibLikeDependency,
    /// `WithCustomStdlibRustProjectDescriptor(delegate, path)`.
    WithCustomStdlib {
        delegate: Box<ProjectDescriptor>,
        stdlib_path: Option<Utf8PathBuf>,
    },
    /// `WithProcMacros(delegate)` for an arbitrary delegate, as made by test wrapping.
    WithProcMacrosOf(Box<ProjectDescriptor>),
    /// `WithWorkspaceProjectDescriptor` of `RsPathCompletionTest`: the workspace packages
    /// `crate-a` and `crate-b` below the content root.
    WithWorkspace,
    /// `WithWorkspaceAndStdLibProjectDescriptor` of `RsPathCompletionTest`.
    WithWorkspaceAndStdLib,
    /// `EmptyTargetsDescriptor` of `RsDetachedFileInspectionTest`: the test package without
    /// any target.
    EmptyTargets,
    /// `WithRandDependencyRustProjectDescriptor` of `RsThreadRngGenInspectionTest`: the test
    /// package depending on a `rand` package below the content root.
    WithRandDependency,
    /// `WithChronoDependencyRustProjectDescriptor` of `RsChronoFormatCompletionTest`: the test
    /// package named `chrono`.
    WithChronoDependency,
}

/// The structure of a descriptor: a base project, possibly with stdlib or proc macros added.
enum Layer<'a> {
    Base(BaseProject),
    WithRustup {
        delegate: ProjectDescriptor,
        fetch_actual_stdlib_metadata: bool,
    },
    WithProcMacros(&'a ProjectDescriptor),
    OwnedWithProcMacros(ProjectDescriptor),
    WithCustomStdlib {
        delegate: &'a ProjectDescriptor,
        stdlib_path: Option<Utf8PathBuf>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BaseProject {
    Empty,
    Default,
    WithDependency,
    StdlibLike,
    StdlibLikeDependency,
    Workspace,
    EmptyTargets,
    RandDependency,
    Chrono,
}

/// The stdlib a descriptor puts into the project.
#[derive(Clone)]
pub enum StdlibSource {
    Hardcoded(Arc<PrebuiltStdlib>),
    Actual(Arc<PrebuiltStdlib>),
    Custom(Arc<PrebuiltStdlib>),
}

impl StdlibSource {
    pub fn prebuilt(&self) -> &Arc<PrebuiltStdlib> {
        match self {
            StdlibSource::Hardcoded(it) | StdlibSource::Actual(it) | StdlibSource::Custom(it) => it,
        }
    }
}

impl ProjectDescriptor {
    /// The descriptor of a Kotlin `@ProjectDescriptor(<name>::class)` argument.
    pub fn from_kotlin_name(name: &str) -> Option<ProjectDescriptor> {
        let name = name.trim_end_matches("::class");
        let name = name.rsplit('.').next().unwrap_or(name);
        Some(match name {
            "EmptyDescriptor" => ProjectDescriptor::Empty,
            "DefaultDescriptor" => ProjectDescriptor::Default,
            "WithStdlibRustProjectDescriptor" => ProjectDescriptor::WithStdlib,
            "WithActualStdlibRustProjectDescriptor" => ProjectDescriptor::WithActualStdlib,
            "WithStdlibAndDependencyRustProjectDescriptor" => {
                ProjectDescriptor::WithStdlibAndDependency
            }
            "WithStdlibWithSymlinkRustProjectDescriptor" => {
                ProjectDescriptor::WithStdlibWithSymlink
            }
            "WithDependencyRustProjectDescriptor" => ProjectDescriptor::WithDependency,
            "WithProcMacroRustProjectDescriptor" => ProjectDescriptor::WithProcMacros,
            "WithProcMacroAndDependencyRustProjectDescriptor" => {
                ProjectDescriptor::WithProcMacroAndDependency
            }
            "WithProcMacroAndStdlibRustProjectDescriptor" => {
                ProjectDescriptor::WithProcMacroAndStdlib
            }
            "StdlibLikeProjectDescriptor" => ProjectDescriptor::StdlibLike,
            "WithStdlibAndStdlibLikeDependencyRustProjectDescriptor" => {
                ProjectDescriptor::WithStdlibAndStdlibLikeDependency
            }
            "WithWorkspaceAndStdLibProjectDescriptor" => ProjectDescriptor::WithWorkspaceAndStdLib,
            "EmptyTargetsDescriptor" => ProjectDescriptor::EmptyTargets,
            "WithRandDependencyRustProjectDescriptor" => ProjectDescriptor::WithRandDependency,
            "WithChronoDependencyRustProjectDescriptor" => ProjectDescriptor::WithChronoDependency,
            _ => return None,
        })
    }

    fn layer(&self) -> Layer<'_> {
        let rustup = |delegate: ProjectDescriptor| Layer::WithRustup {
            delegate,
            fetch_actual_stdlib_metadata: false,
        };
        match self {
            ProjectDescriptor::Empty => Layer::Base(BaseProject::Empty),
            ProjectDescriptor::Default => Layer::Base(BaseProject::Default),
            ProjectDescriptor::WithDependency => Layer::Base(BaseProject::WithDependency),
            ProjectDescriptor::StdlibLike => Layer::Base(BaseProject::StdlibLike),
            ProjectDescriptor::WithStdlib => rustup(ProjectDescriptor::Default),
            ProjectDescriptor::WithActualStdlib => Layer::WithRustup {
                delegate: ProjectDescriptor::Default,
                fetch_actual_stdlib_metadata: true,
            },
            ProjectDescriptor::WithStdlibAndDependency => rustup(ProjectDescriptor::WithDependency),
            ProjectDescriptor::StdlibLikeDependency => {
                Layer::Base(BaseProject::StdlibLikeDependency)
            }
            ProjectDescriptor::WithStdlibAndStdlibLikeDependency => {
                rustup(ProjectDescriptor::StdlibLikeDependency)
            }
            ProjectDescriptor::WithStdlibWithSymlink => Layer::WithCustomStdlib {
                delegate: &ProjectDescriptor::Default,
                stdlib_path: std::env::var("RUST_SRC_WITH_SYMLINK")
                    .ok()
                    .map(Utf8PathBuf::from),
            },
            ProjectDescriptor::WithProcMacros => {
                Layer::OwnedWithProcMacros(ProjectDescriptor::Default)
            }
            ProjectDescriptor::WithProcMacroAndDependency => {
                Layer::OwnedWithProcMacros(ProjectDescriptor::WithDependency)
            }
            ProjectDescriptor::WithProcMacroAndStdlib => {
                Layer::OwnedWithProcMacros(ProjectDescriptor::WithStdlib)
            }
            ProjectDescriptor::WithCustomStdlib {
                delegate,
                stdlib_path,
            } => Layer::WithCustomStdlib {
                delegate,
                stdlib_path: stdlib_path.clone(),
            },
            ProjectDescriptor::WithProcMacrosOf(delegate) => Layer::WithProcMacros(delegate),
            ProjectDescriptor::WithWorkspace => Layer::Base(BaseProject::Workspace),
            ProjectDescriptor::WithWorkspaceAndStdLib => rustup(ProjectDescriptor::WithWorkspace),
            ProjectDescriptor::EmptyTargets => Layer::Base(BaseProject::EmptyTargets),
            ProjectDescriptor::WithRandDependency => Layer::Base(BaseProject::RandDependency),
            ProjectDescriptor::WithChronoDependency => Layer::Base(BaseProject::Chrono),
        }
    }

    /// Whether this descriptor already adds the test proc macros, `is WithProcMacros`.
    pub fn has_proc_macros(&self) -> bool {
        matches!(
            self.layer(),
            Layer::WithProcMacros(_) | Layer::OwnedWithProcMacros(_)
        )
    }

    /// `wrapProjectDescriptorWithProcMacros`: `None` if the descriptor has proc macros already.
    pub fn with_proc_macros(&self) -> Option<ProjectDescriptor> {
        if self.has_proc_macros() {
            return None;
        }
        Some(match self {
            ProjectDescriptor::Default => ProjectDescriptor::WithProcMacros,
            other => ProjectDescriptor::WithProcMacrosOf(Box::new(other.clone())),
        })
    }

    /// Why tests with this descriptor cannot run on this machine, `skipTestReason`.
    pub fn skip_test_reason(&self) -> Option<String> {
        match self.layer() {
            Layer::Base(_) => None,
            Layer::WithRustup {
                delegate,
                fetch_actual_stdlib_metadata,
            } => {
                let Some(toolchain) = test_toolchain() else {
                    return Some("No rustup".to_owned());
                };
                let stdlib = if fetch_actual_stdlib_metadata {
                    toolchain.actual_stdlib()
                } else {
                    toolchain.hardcoded_stdlib()
                };
                if stdlib.is_none() {
                    return Some("No stdlib".to_owned());
                }
                delegate.skip_test_reason()
            }
            Layer::WithProcMacros(delegate) => {
                proc_macro_skip_reason().or_else(|| delegate.skip_test_reason())
            }
            Layer::OwnedWithProcMacros(delegate) => {
                proc_macro_skip_reason().or_else(|| delegate.skip_test_reason())
            }
            Layer::WithCustomStdlib {
                delegate,
                stdlib_path,
            } => {
                if stdlib_path.is_none() {
                    return Some("No stdlib".to_owned());
                }
                delegate.skip_test_reason()
            }
        }
    }

    /// The toolchain information of the project, `rustcInfo`.
    pub fn rustc_info(&self) -> Option<RustcInfo> {
        match self.layer() {
            Layer::Base(_) | Layer::WithCustomStdlib { .. } => None,
            Layer::WithRustup { .. } => test_toolchain()?.rustc_info.clone(),
            Layer::WithProcMacros(delegate) => delegate
                .rustc_info()
                .or_else(|| test_toolchain()?.rustc_info.clone()),
            Layer::OwnedWithProcMacros(delegate) => delegate
                .rustc_info()
                .or_else(|| test_toolchain()?.rustc_info.clone()),
        }
    }

    /// The directory macro expansions are cached in, `macroExpansionCachingKey`.
    pub fn macro_expansion_caching_key(&self) -> Option<&'static str> {
        match self.layer() {
            Layer::Base(_) | Layer::WithCustomStdlib { .. } => None,
            Layer::WithRustup {
                fetch_actual_stdlib_metadata,
                ..
            } => Some(if fetch_actual_stdlib_metadata {
                "actual_std"
            } else {
                "std"
            }),
            Layer::WithProcMacros(delegate) => delegate.macro_expansion_caching_key(),
            Layer::OwnedWithProcMacros(delegate) => delegate.macro_expansion_caching_key(),
        }
    }

    /// The prebuilt standard library the project includes, if any.
    pub fn stdlib(&self) -> Option<StdlibSource> {
        match self.layer() {
            Layer::Base(_) => None,
            Layer::WithRustup {
                fetch_actual_stdlib_metadata: true,
                ..
            } => prebuilt_actual_stdlib().map(StdlibSource::Actual),
            Layer::WithRustup { .. } => prebuilt_stdlib().map(StdlibSource::Hardcoded),
            Layer::WithProcMacros(delegate) => delegate.stdlib(),
            Layer::OwnedWithProcMacros(delegate) => delegate.stdlib(),
            Layer::WithCustomStdlib { stdlib_path, .. } => {
                prebuilt_custom_stdlib(stdlib_path.as_deref()?).map(StdlibSource::Custom)
            }
        }
    }

    /// The workspace of the test project rooted at `content_root` (a VFS URL), or `None` for
    /// no project, `createTestCargoWorkspace`.
    #[track_caller]
    pub fn create_test_cargo_workspace(&self, content_root: &str) -> Option<CargoWorkspace> {
        match self.layer() {
            Layer::Base(base) => base.create_test_cargo_workspace(content_root),
            Layer::WithRustup { delegate, .. } => {
                let stdlib = self
                    .stdlib()
                    .expect("the stdlib of a descriptor without skip reason");
                let toolchain = test_toolchain().expect("a toolchain");
                let rustc_version = toolchain
                    .rustc_info
                    .as_ref()
                    .and_then(|it| it.version.as_ref());
                let workspace = delegate
                    .create_test_cargo_workspace(content_root)
                    .expect("the delegate of `WithRustup` creates a workspace");
                Some(workspace.with_stdlib(
                    stdlib.prebuilt().stdlib(),
                    toolchain.cfg_options.clone(),
                    rustc_version,
                ))
            }
            Layer::WithProcMacros(delegate) => with_proc_macros(delegate, content_root),
            Layer::OwnedWithProcMacros(delegate) => with_proc_macros(&delegate, content_root),
            Layer::WithCustomStdlib { delegate, .. } => {
                let stdlib = self.stdlib()?;
                let workspace = delegate.create_test_cargo_workspace(content_root)?;
                Some(workspace.with_stdlib(stdlib.prebuilt().stdlib(), CfgOptions::default(), None))
            }
        }
    }
}

#[track_caller]
fn with_proc_macros(delegate: &ProjectDescriptor, content_root: &str) -> Option<CargoWorkspace> {
    let package = match proc_macro_package() {
        Ok(package) => package.clone(),
        Err(error) => panic!("Proc macro crate is not compiled successfully: {error}"),
    };
    let workspace = delegate
        .create_test_cargo_workspace(content_root)
        .expect("the delegate of `WithProcMacros` creates a workspace");
    Some(workspace.with_implicit_dependency(package))
}

/// The path part of a VFS URL, `Urls.newFromIdea(contentRoot).path`.
fn url_path(content_root: &str) -> Utf8PathBuf {
    Utf8PathBuf::from(VfsPath::parse(content_root).as_str())
}

impl BaseProject {
    fn create_test_cargo_workspace(self, content_root: &str) -> Option<CargoWorkspace> {
        let packages = match self {
            BaseProject::Empty => return None,
            BaseProject::Default => vec![test_cargo_package(content_root, "test-package")],
            BaseProject::Chrono => vec![test_cargo_package(content_root, "chrono")],
            BaseProject::StdlibLike => vec![CargoWorkspaceDataPackage {
                origin: PackageOrigin::Stdlib,
                ..test_cargo_package(content_root, "test-package")
            }],
            BaseProject::StdlibLikeDependency => vec![
                test_cargo_package(content_root, "test-package"),
                external_package(&format!("{content_root}/core"), Some("lib.rs"), "core"),
                external_package(&format!("{content_root}/alloc"), Some("lib.rs"), "alloc"),
                external_package(&format!("{content_root}/std"), Some("lib.rs"), "std"),
            ],
            BaseProject::WithDependency => return Some(with_dependency_workspace(content_root)),
            BaseProject::RandDependency => {
                return Some(with_rand_dependency_workspace(content_root));
            }
            BaseProject::Workspace => vec![
                test_cargo_package(&format!("{content_root}/crate-a"), "crate-a"),
                test_cargo_package(&format!("{content_root}/crate-b"), "crate-b"),
            ],
            BaseProject::EmptyTargets => vec![CargoWorkspaceDataPackage {
                targets: Vec::new(),
                ..test_cargo_package(content_root, "test-package")
            }],
        };
        Some(deserialize(
            url_path(content_root).join("workspace/Cargo.toml"),
            packages,
            FxHashMap::default(),
            content_root,
        ))
    }
}

fn deserialize(
    manifest: Utf8PathBuf,
    packages: Vec<CargoWorkspaceDataPackage>,
    dependencies: FxHashMap<PackageId, IndexSet<CargoWorkspaceDataDependency>>,
    content_root: &str,
) -> CargoWorkspace {
    let data = CargoWorkspaceData {
        packages,
        dependencies,
        raw_dependencies: FxHashMap::default(),
        workspace_root_url: Some(content_root.to_owned()),
    };
    // The ported tests expect intellij-rust's feature model, where all features are enabled.
    CargoWorkspace::deserialize(
        manifest,
        &data,
        CfgOptions::default(),
        CargoConfig::default(),
    )
    .with_feature_activation(FeatureActivation::All)
}

fn test_target(
    crate_root_url: String,
    name: &str,
    kind: TargetKind,
    doctest: bool,
) -> CargoWorkspaceDataTarget {
    CargoWorkspaceDataTarget {
        crate_root_url,
        name: name.to_owned(),
        kind,
        edition: default_edition_for_tests(),
        doctest,
        required_features: Vec::new(),
    }
}

/// `testCargoPackage`: a workspace package with every kind of target.
pub fn test_cargo_package(content_root: &str, name: &str) -> CargoWorkspaceDataPackage {
    let lib = || LibKinds::of(&[LibKind::Lib]);
    let target = |path: &str, kind: TargetKind| {
        test_target(format!("{content_root}/{path}"), name, kind, true)
    };
    CargoWorkspaceDataPackage {
        id: format!("{name} 0.0.1"),
        content_root_url: content_root.to_owned(),
        name: name.to_owned(),
        version: "0.0.1".to_owned(),
        targets: vec![
            target("main.rs", TargetKind::Bin),
            target("lib.rs", TargetKind::Lib(lib())),
            target("bin/a.rs", TargetKind::Bin),
            target("bin/a/main.rs", TargetKind::Bin),
            target("tests/a.rs", TargetKind::Test),
            target("tests/b.rs", TargetKind::Test),
            target("tests/a/main.rs", TargetKind::Test),
            target("bench/a.rs", TargetKind::Bench),
            target("bench/a/main.rs", TargetKind::Bench),
            target("example/a.rs", TargetKind::ExampleBin),
            target("example/a/main.rs", TargetKind::ExampleBin),
            target("example-lib/a.rs", TargetKind::ExampleLib(lib())),
            test_target(
                format!("{content_root}/build.rs"),
                "build_script_build",
                TargetKind::CustomBuild,
                false,
            ),
        ],
        source: None,
        origin: PackageOrigin::Workspace,
        edition: default_edition_for_tests(),
        features: IndexMap::new(),
        enabled_features: FxHashSet::default(),
        cfg_options: Some(CfgOptions::empty()),
        env: FxHashMap::default(),
        out_dir_url: None,
        proc_macro_artifact: None,
    }
}

/// `externalPackage` with the default version, origin and library kind.
pub fn external_package(
    content_root: &str,
    source: Option<&str>,
    name: &str,
) -> CargoWorkspaceDataPackage {
    external_package_with(
        content_root,
        source,
        name,
        name,
        "0.0.1",
        LibKind::Lib,
        None,
    )
}

/// `externalPackage`: a dependency package with a single library target.
pub fn external_package_with(
    content_root: &str,
    source: Option<&str>,
    name: &str,
    target_name: &str,
    version: &str,
    lib_kind: LibKind,
    proc_macro_artifact: Option<ProcMacroArtifact>,
) -> CargoWorkspaceDataPackage {
    let crate_root_url = source.map_or_else(String::new, |it| format!("{content_root}/{it}"));
    CargoWorkspaceDataPackage {
        id: format!("{name} {version}"),
        content_root_url: content_root.to_owned(),
        name: name.to_owned(),
        version: version.to_owned(),
        targets: vec![test_target(
            crate_root_url,
            target_name,
            TargetKind::Lib(LibKinds::of(&[lib_kind])),
            true,
        )],
        source: source.map(str::to_owned),
        origin: PackageOrigin::Dependency,
        edition: default_edition_for_tests(),
        features: IndexMap::new(),
        enabled_features: FxHashSet::default(),
        cfg_options: Some(CfgOptions::empty()),
        env: FxHashMap::default(),
        out_dir_url: None,
        proc_macro_artifact,
    }
}

fn dep(id: &str, name: Option<&str>, kind: DepKind) -> CargoWorkspaceDataDependency {
    CargoWorkspaceDataDependency {
        id: id.to_owned(),
        name: name.map(str::to_owned),
        dep_kinds: vec![DepKindInfo::new(kind)],
    }
}

/// `WithDependencyRustProjectDescriptor.createTestCargoWorkspace`.
fn with_dependency_workspace(content_root: &str) -> CargoWorkspace {
    let artifact = |path: &str, seed: &str| ProcMacroArtifact {
        path: PathBuf::from(path),
        hash: HashCode::compute(seed),
    };
    let sub = |dir: &str| format!("{content_root}/{dir}");
    let ext = |dir: &str, name: &str, target: &str| {
        external_package_with(
            &sub(dir),
            Some("lib.rs"),
            name,
            target,
            "0.0.1",
            LibKind::Lib,
            None,
        )
    };
    let test_package = test_cargo_package(content_root, "test-package");
    let dep_lib = ext("dep-lib", "dep-lib", "dep-lib-target");
    let dep_lib_new = external_package_with(
        &sub("dep-lib-new"),
        Some("lib.rs"),
        "dep-lib",
        "dep-lib-target",
        "0.0.2",
        LibKind::Lib,
        None,
    );
    let dep_lib_2 = ext("dep-lib-2", "dep-lib-2", "dep-lib-target-2");
    let dep_lib_with_cyclic_dep = ext(
        "dep-lib-with-cyclic-dep",
        "dep-lib-with-cyclic-dep",
        "dep-lib-with-cyclic-dep",
    );
    let dep_lib_to_be_renamed = ext(
        "dep-lib-to-be-renamed",
        "dep-lib-to-be-renamed",
        "dep-lib-to-be-renamed-target",
    );
    let no_src_lib = external_package_with(
        "",
        None,
        "nosrc-lib",
        "nosrc-lib-target",
        "0.0.1",
        LibKind::Lib,
        None,
    );
    let no_source_lib = CargoWorkspaceDataPackage {
        source: None,
        ..ext("no-source-lib", "no-source-lib", "no-source-lib")
    };
    let trans_lib = ext("trans-lib", "trans-lib", "trans-lib");
    let trans_lib_2 = ext("trans-lib-2", "trans-lib-2", "trans-lib-2");
    let trans_common_lib = ext("trans-common-lib", "trans-common-lib", "trans-common-lib");
    let raw_identifier_lib = ext("loop", "loop", "loop");
    let proc_macro = |dir: &str, name: &str, artifact: Option<ProcMacroArtifact>| {
        external_package_with(
            &sub(dir),
            Some("lib.rs"),
            name,
            name,
            "0.0.1",
            LibKind::ProcMacro,
            artifact,
        )
    };
    let dep_proc_macro = proc_macro(
        "dep-proc-macro",
        "dep-proc-macro",
        Some(artifact("/test/proc_macro_artifact", "test")),
    );
    let dep_proc_macro_2 = proc_macro(
        "dep-proc-macro-2",
        "dep-proc-macro-2",
        Some(artifact("/test/proc_macro_artifact2", "test2")),
    );
    let dep_proc_macro_3 = proc_macro(
        "dep-proc-macro-unsuccessfully-compiled",
        "dep-proc-unsuccessfully-compiled",
        None,
    );
    let cyclic_dep_lib_dev_dep = ext(
        "cyclic-dep-lib-dev-dep",
        "cyclic-dep-lib-dev-dep",
        "cyclic-dep-lib-dev-dep",
    );

    let normal = |id: &str| dep(id, None, DepKind::Normal);
    let mut dependencies: FxHashMap<PackageId, IndexSet<CargoWorkspaceDataDependency>> =
        FxHashMap::default();
    dependencies.insert(
        test_package.id.clone(),
        [
            normal(&dep_lib.id),
            normal(&dep_lib_2.id),
            dep(
                &dep_lib_to_be_renamed.id,
                Some("dep_lib_renamed"),
                DepKind::Normal,
            ),
            normal(&no_src_lib.id),
            normal(&no_source_lib.id),
            normal(&dep_proc_macro.id),
            normal(&dep_proc_macro_2.id),
            normal(&dep_proc_macro_3.id),
            normal(&raw_identifier_lib.id),
        ]
        .into_iter()
        .collect(),
    );
    dependencies.insert(
        dep_lib.id.clone(),
        [
            normal(&trans_lib.id),
            normal(&dep_lib_new.id),
            normal(&trans_common_lib.id),
        ]
        .into_iter()
        .collect(),
    );
    dependencies.insert(
        dep_lib_2.id.clone(),
        [normal(&trans_common_lib.id)].into_iter().collect(),
    );
    dependencies.insert(
        dep_lib_with_cyclic_dep.id.clone(),
        [dep(&cyclic_dep_lib_dev_dep.id, None, DepKind::Development)]
            .into_iter()
            .collect(),
    );
    dependencies.insert(
        trans_lib.id.clone(),
        [normal(&trans_lib_2.id)].into_iter().collect(),
    );
    dependencies.insert(
        cyclic_dep_lib_dev_dep.id.clone(),
        [normal(&dep_lib_with_cyclic_dep.id)].into_iter().collect(),
    );

    let packages = vec![
        test_package,
        dep_lib,
        dep_lib_new,
        dep_lib_2,
        dep_lib_with_cyclic_dep,
        dep_lib_to_be_renamed,
        no_src_lib,
        no_source_lib,
        trans_lib,
        trans_lib_2,
        trans_common_lib,
        raw_identifier_lib,
        dep_proc_macro,
        dep_proc_macro_2,
        dep_proc_macro_3,
        cyclic_dep_lib_dev_dep,
    ];
    deserialize(
        Utf8Path::new("/my-crate/Cargo.toml").to_owned(),
        packages,
        dependencies,
        content_root,
    )
}

/// `WithRandDependencyRustProjectDescriptor.createTestCargoWorkspace`.
fn with_rand_dependency_workspace(content_root: &str) -> CargoWorkspace {
    let rand = external_package(&format!("{content_root}/rand"), Some("lib.rs"), "rand");
    let test_package = test_cargo_package(content_root, "test-package");
    let mut dependencies: FxHashMap<PackageId, IndexSet<CargoWorkspaceDataDependency>> =
        FxHashMap::default();
    dependencies.insert(
        test_package.id.clone(),
        [dep(&rand.id, None, DepKind::Normal)].into_iter().collect(),
    );
    deserialize(
        url_path(content_root).join("workspace/Cargo.toml"),
        vec![test_package, rand],
        dependencies,
        content_root,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOT: &str = "memory:///src";

    #[test]
    fn kotlin_names() {
        assert_eq!(
            ProjectDescriptor::from_kotlin_name("WithStdlibRustProjectDescriptor::class"),
            Some(ProjectDescriptor::WithStdlib)
        );
        assert_eq!(
            ProjectDescriptor::from_kotlin_name("org.rust.EmptyDescriptor::class"),
            Some(ProjectDescriptor::Empty)
        );
        assert_eq!(ProjectDescriptor::from_kotlin_name("Nope::class"), None);
    }

    #[test]
    fn default_workspace() {
        assert!(
            ProjectDescriptor::Empty
                .create_test_cargo_workspace(ROOT)
                .is_none()
        );
        let ws = ProjectDescriptor::Default
            .create_test_cargo_workspace(ROOT)
            .unwrap();
        assert_eq!(ws.manifest_path(), "/src/workspace/Cargo.toml");
        let packages: Vec<_> = ws.packages().collect();
        assert_eq!(packages.len(), 1);
        let pkg = &packages[0];
        assert_eq!(pkg.name(), "test-package");
        assert_eq!(pkg.origin(), PackageOrigin::Workspace);
        assert_eq!(pkg.targets().len(), 13);
        assert!(ws.is_crate_root(&VfsPath::new_memory("/src/main.rs")));
        assert!(ws.is_crate_root(&VfsPath::new_memory("/src/example-lib/a.rs")));
        let build = ws
            .find_target_by_crate_root(&VfsPath::new_memory("/src/build.rs"))
            .unwrap();
        assert_eq!(build.name(), "build_script_build");
        assert!(!build.doctest());
        assert!(ProjectDescriptor::Default.skip_test_reason().is_none());
        assert!(ProjectDescriptor::Default.rustc_info().is_none());
    }

    #[test]
    fn workspace_of_two_packages() {
        assert_eq!(
            ProjectDescriptor::from_kotlin_name("WithWorkspaceAndStdLibProjectDescriptor::class"),
            Some(ProjectDescriptor::WithWorkspaceAndStdLib)
        );
        let ws = ProjectDescriptor::WithWorkspace
            .create_test_cargo_workspace(ROOT)
            .unwrap();
        assert_eq!(ws.manifest_path(), "/src/workspace/Cargo.toml");
        let names: Vec<_> = ws.packages().map(|it| it.name().to_owned()).collect();
        assert_eq!(names, ["crate-a", "crate-b"]);
        assert!(ws.is_crate_root(&VfsPath::new_memory("/src/crate-a/main.rs")));
        assert!(ws.is_crate_root(&VfsPath::new_memory("/src/crate-b/lib.rs")));
        assert!(!ws.is_crate_root(&VfsPath::new_memory("/src/main.rs")));
        assert_eq!(
            ProjectDescriptor::WithWorkspaceAndStdLib.macro_expansion_caching_key(),
            Some("std")
        );
    }

    #[test]
    fn stdlib_like_workspaces() {
        let ws = ProjectDescriptor::StdlibLike
            .create_test_cargo_workspace(ROOT)
            .unwrap();
        assert_eq!(
            ws.packages().next().unwrap().origin(),
            PackageOrigin::Stdlib
        );
    }

    #[test]
    fn dependency_workspace() {
        let ws = ProjectDescriptor::WithDependency
            .create_test_cargo_workspace(ROOT)
            .unwrap();
        assert_eq!(ws.manifest_path(), "/my-crate/Cargo.toml");
        assert_eq!(ws.packages().len(), 16);
        let test_package = ws.find_package_by_name("test-package", None).unwrap();
        let deps: Vec<String> = test_package
            .dependencies()
            .map(|it| it.name().to_owned())
            .collect();
        assert!(deps.contains(&"dep_lib_renamed".to_owned()), "{deps:?}");
        assert!(deps.contains(&"dep_lib_target".to_owned()), "{deps:?}");
        let proc_macro = ws.find_package_by_name("dep-proc-macro", None).unwrap();
        assert!(proc_macro.proc_macro_artifact().is_some());
        assert!(proc_macro.targets().next().unwrap().kind().is_proc_macro());
        let renamed_new = ws
            .packages()
            .find(|it| it.name() == "dep-lib" && it.version() == "0.0.2")
            .unwrap();
        assert_eq!(renamed_new.content_root_url(), "memory:///src/dep-lib-new");
    }

    #[test]
    fn rand_dependency_workspace() {
        assert_eq!(
            ProjectDescriptor::from_kotlin_name("WithRandDependencyRustProjectDescriptor::class"),
            Some(ProjectDescriptor::WithRandDependency)
        );
        let ws = ProjectDescriptor::WithRandDependency
            .create_test_cargo_workspace(ROOT)
            .unwrap();
        assert_eq!(ws.manifest_path(), "/src/workspace/Cargo.toml");
        let test_package = ws.find_package_by_name("test-package", None).unwrap();
        let deps: Vec<String> = test_package
            .dependencies()
            .map(|it| it.name().to_owned())
            .collect();
        assert_eq!(deps, ["rand"]);
        assert!(ws.is_crate_root(&VfsPath::new_memory("/src/rand/lib.rs")));
    }

    #[test]
    fn chrono_workspace() {
        assert_eq!(
            ProjectDescriptor::from_kotlin_name("WithChronoDependencyRustProjectDescriptor::class"),
            Some(ProjectDescriptor::WithChronoDependency)
        );
        let ws = ProjectDescriptor::WithChronoDependency
            .create_test_cargo_workspace(ROOT)
            .unwrap();
        assert_eq!(ws.manifest_path(), "/src/workspace/Cargo.toml");
        assert_eq!(ws.packages().len(), 1);
        let package = ws.find_package_by_name("chrono", None).unwrap();
        assert_eq!(package.dependencies().count(), 0);
        assert!(ws.is_crate_root(&VfsPath::new_memory("/src/main.rs")));
    }

    #[test]
    fn proc_macro_wrapping() {
        assert_eq!(
            ProjectDescriptor::Default.with_proc_macros(),
            Some(ProjectDescriptor::WithProcMacros)
        );
        assert_eq!(ProjectDescriptor::WithProcMacros.with_proc_macros(), None);
        assert_eq!(
            ProjectDescriptor::WithStdlib.with_proc_macros(),
            Some(ProjectDescriptor::WithProcMacrosOf(Box::new(
                ProjectDescriptor::WithStdlib
            )))
        );
        assert!(ProjectDescriptor::WithProcMacroAndStdlib.has_proc_macros());
    }

    #[test]
    fn caching_keys() {
        assert_eq!(
            ProjectDescriptor::Default.macro_expansion_caching_key(),
            None
        );
        assert_eq!(
            ProjectDescriptor::WithStdlib.macro_expansion_caching_key(),
            Some("std")
        );
        assert_eq!(
            ProjectDescriptor::WithActualStdlib.macro_expansion_caching_key(),
            Some("actual_std")
        );
        assert_eq!(
            ProjectDescriptor::WithProcMacroAndStdlib.macro_expansion_caching_key(),
            Some("std")
        );
    }

    #[test]
    fn with_stdlib_workspace() {
        if ProjectDescriptor::WithStdlib.skip_test_reason().is_some() {
            eprintln!("no stdlib, skipping");
            return;
        }
        let ws = ProjectDescriptor::WithStdlib
            .create_test_cargo_workspace(ROOT)
            .unwrap();
        assert!(ws.has_standard_library());
        let core = ws.find_package_by_name("core", Some(true)).unwrap();
        assert_eq!(core.origin(), PackageOrigin::Stdlib);
        let test_package = ws.find_package_by_name("test-package", None).unwrap();
        assert!(test_package.dependencies().any(|it| it.name() == "std"));
    }
}
