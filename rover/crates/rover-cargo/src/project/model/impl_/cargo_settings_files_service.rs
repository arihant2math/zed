//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/project/model/impl/CargoSettingsFilesService.kt

use std::sync::Arc;

use parking_lot::RwLock;
use rover_base::experiments::RsExperiments;
use rover_base::openapiext::is_feature_enabled;
use rover_base::vfs::{Vfs, VfsPath};
use rustc_hash::{FxHashMap, FxHashSet};

use crate::cargo::CargoConstants;
use crate::project::model::{CargoProject, CargoProjectsService};
use crate::project::workspace::{Package, PackageOrigin};

const IMPLICIT_TARGET_FILES: [&str; 2] = ["src/main.rs", "src/lib.rs"];

const IMPLICIT_TARGET_DIRS: [&str; 4] = ["src/bin", "examples", "tests", "benches"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SettingFileType {
    Config,
    ImplicitTarget,
}

pub type SettingsFiles = FxHashMap<String, SettingFileType>;

/// Collects the files whose changes require reloading the Cargo projects.
#[derive(Debug)]
pub struct CargoSettingsFilesService {
    vfs: Arc<Vfs>,
    settings_files_cache: RwLock<Option<Arc<SettingsFiles>>>,
}

impl CargoSettingsFilesService {
    pub fn new(vfs: Arc<Vfs>) -> CargoSettingsFilesService {
        CargoSettingsFilesService {
            vfs,
            settings_files_cache: RwLock::new(None),
        }
    }

    pub fn collect_settings_files(
        &self,
        cargo_projects: &dyn CargoProjectsService,
        use_cache: bool,
    ) -> Arc<SettingsFiles> {
        if use_cache && let Some(cached) = self.settings_files_cache.read().clone() {
            return cached;
        }
        let mut result = SettingsFiles::default();
        for cargo_project in cargo_projects.all_projects() {
            self.collect_project_settings_files(&cargo_project, &mut result);
        }
        let result = Arc::new(result);
        *self.settings_files_cache.write() = Some(result.clone());
        result
    }

    fn collect_project_settings_files(
        &self,
        cargo_project: &CargoProject,
        out: &mut SettingsFiles,
    ) {
        if let Some(root) = cargo_project.root_dir() {
            let root_path = root.as_str();
            for file in [
                CargoConstants::MANIFEST_FILE.to_owned(),
                CargoConstants::LOCK_FILE.to_owned(),
                CargoConstants::TOOLCHAIN_FILE.to_owned(),
                CargoConstants::TOOLCHAIN_TOML_FILE.to_owned(),
                format!(".cargo/{}", CargoConstants::CONFIG_FILE),
                format!(".cargo/{}", CargoConstants::CONFIG_TOML_FILE),
            ] {
                out.insert(format!("{root_path}/{file}"), SettingFileType::Config);
            }
        }

        let workspace_packages = cargo_project
            .workspace()
            .into_iter()
            .flat_map(|it| it.packages())
            .filter(|it| it.origin() == PackageOrigin::Workspace);
        for pkg in workspace_packages {
            self.collect_package_settings_files(&pkg, out);
        }
    }

    fn collect_package_settings_files(&self, pkg: &Package, out: &mut SettingsFiles) {
        let Some(root) = self.vfs.find_file(&pkg.content_root()).map(|it| it.path()) else {
            return;
        };
        out.insert(
            format!("{}/{}", root.as_str(), CargoConstants::MANIFEST_FILE),
            SettingFileType::Config,
        );

        // Only existing implicit target files are tracked: the creation of new files is
        // reported separately.
        for target in CargoSettingsFilesService::collect_implicit_targets(&self.vfs, pkg) {
            out.insert(target.as_str().to_owned(), SettingFileType::ImplicitTarget);
        }

        if is_feature_enabled(RsExperiments::EVALUATE_BUILD_SCRIPTS) {
            // Ideally, we should add any child module of build script target as config files
            // as well. But it's a quite rare case, so let's implement it separately if it's
            // really needed
            if let Some(build_script_file) = find_build_script_file(&self.vfs, pkg) {
                out.insert(
                    build_script_file.as_str().to_owned(),
                    SettingFileType::Config,
                );
            }
        }

        if is_any_proc_macro_expansion_enabled() {
            let proc_macro_lib_crate_root = pkg
                .targets()
                .find(|it| it.kind().is_proc_macro())
                .and_then(|it| self.vfs.find_file(&it.crate_root()).map(|it| it.path()));
            if let Some(crate_root) = proc_macro_lib_crate_root {
                // Ideally, we should add any child module of proc macro lib target as config
                // files as well.
                out.insert(crate_root.as_str().to_owned(), SettingFileType::Config);
            }
        }
    }

    /// The existing files Cargo would infer targets from in the absence of explicit targets.
    pub fn collect_implicit_targets(vfs: &Vfs, pkg: &Package) -> FxHashSet<VfsPath> {
        let Some(root) = vfs.find_file(&pkg.content_root()) else {
            return FxHashSet::default();
        };
        let mut out = FxHashSet::default();

        for target_file_name in IMPLICIT_TARGET_FILES {
            if let Some(file) = root.find_file_by_relative_path(target_file_name) {
                out.insert(file.path());
            }
        }

        if let Some(build_script_file) = find_build_script_file(vfs, pkg) {
            out.insert(build_script_file);
        }

        for target_dir_name in IMPLICIT_TARGET_DIRS {
            let Some(dir) = root.find_file_by_relative_path(target_dir_name) else {
                continue;
            };
            for file in dir.children() {
                if !file.is_directory() && file.extension().as_deref() == Some("rs") {
                    out.insert(file.path());
                }
            }
        }

        out
    }
}

fn find_build_script_file(vfs: &Vfs, pkg: &Package) -> Option<VfsPath> {
    let from_target = pkg
        .targets()
        .find(|it| it.kind().is_custom_build())
        .and_then(|it| vfs.find_file(&it.crate_root()));
    from_target
        .or_else(|| {
            vfs.find_file(&pkg.content_root())?
                .find_file_by_relative_path(CargoConstants::BUILD_FILE)
        })
        .map(|it| it.path())
}

fn is_any_proc_macro_expansion_enabled() -> bool {
    is_feature_enabled(RsExperiments::EVALUATE_BUILD_SCRIPTS)
        && is_feature_enabled(RsExperiments::PROC_MACROS)
        && [
            RsExperiments::FN_LIKE_PROC_MACROS,
            RsExperiments::DERIVE_PROC_MACROS,
            RsExperiments::ATTR_PROC_MACROS,
        ]
        .into_iter()
        .any(is_feature_enabled)
}
