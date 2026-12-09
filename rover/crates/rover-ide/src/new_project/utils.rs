//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/newProject/Utils.kt

use camino::{Utf8Path, Utf8PathBuf};
use rover_base::cancel::CancellationToken;
use rover_base::openapiext::RsProcessResult;
use rover_cargo::toolchain::tools::cargo::{Cargo, CargoProjectContext, GeneratedFilesHolder};

use super::rs_project_template::{
    RsCustomTemplate, RsGenericTemplate, RsProjectTemplate, RsProjectTemplateKind,
};

/// A file the client should open after a project has been generated.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FileToOpen {
    pub path: Utf8PathBuf,
    pub focus: bool,
}

/// A run configuration to create and select for a freshly generated project.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum DefaultRunConfiguration {
    Cargo {
        name: String,
        command: String,
        working_directory: Option<Utf8PathBuf>,
    },
    WasmPack {
        name: String,
        working_directory: Option<Utf8PathBuf>,
    },
}

pub trait UtilsExt {
    fn make_project(
        &self,
        context: &dyn CargoProjectContext,
        owner: &CancellationToken,
        base_dir: &Utf8Path,
        name: &str,
        template: &RsProjectTemplate,
        vcs: Option<&str>,
    ) -> RsProcessResult<GeneratedFilesHolder>;
}

impl UtilsExt for Cargo {
    fn make_project(
        &self,
        context: &dyn CargoProjectContext,
        owner: &CancellationToken,
        base_dir: &Utf8Path,
        name: &str,
        template: &RsProjectTemplate,
        vcs: Option<&str>,
    ) -> RsProcessResult<GeneratedFilesHolder> {
        match &template.kind {
            RsProjectTemplateKind::Generic(_) => {
                self.init(context, owner, base_dir, name, template.is_binary, vcs)
            }
            RsProjectTemplateKind::Custom(custom) => {
                self.generate(context, owner, base_dir, name, custom.url(), vcs)
            }
        }
    }
}

pub fn open_files(files: &GeneratedFilesHolder) -> Vec<FileToOpen> {
    let manifest = FileToOpen {
        path: files.manifest.clone(),
        focus: false,
    };
    let sources = files.source_files.iter().map(|file| FileToOpen {
        path: file.clone(),
        focus: true,
    });
    std::iter::once(manifest).chain(sources).collect()
}

pub fn make_default_run_configuration(
    project_name: &str,
    project_base_path: Option<&Utf8Path>,
    template: &RsProjectTemplate,
) -> Option<DefaultRunConfiguration> {
    let factory = DefaultRunConfigurationFactory::new(project_name, project_base_path);
    match &template.kind {
        RsProjectTemplateKind::Generic(RsGenericTemplate::CargoBinaryTemplate) => {
            Some(factory.create_cargo_run_configuration())
        }
        RsProjectTemplateKind::Generic(RsGenericTemplate::CargoLibraryTemplate) => {
            Some(factory.create_cargo_test_configuration())
        }
        RsProjectTemplateKind::Custom(RsCustomTemplate::WasmPackTemplate) => {
            Some(factory.create_wasm_pack_build_configuration())
        }
        RsProjectTemplateKind::Custom(_) => None,
    }
}

struct DefaultRunConfigurationFactory<'a> {
    project_base_path: Option<&'a Utf8Path>,
    cargo_project_name: String,
}

impl<'a> DefaultRunConfigurationFactory<'a> {
    fn new(project_name: &str, project_base_path: Option<&'a Utf8Path>) -> Self {
        DefaultRunConfigurationFactory {
            project_base_path,
            cargo_project_name: project_name.replace(' ', "_"),
        }
    }

    fn create_cargo_run_configuration(&self) -> DefaultRunConfiguration {
        DefaultRunConfiguration::Cargo {
            name: "Run".to_owned(),
            command: format!("run --package {0} --bin {0}", self.cargo_project_name),
            working_directory: self.project_base_path.map(Utf8Path::to_path_buf),
        }
    }

    fn create_cargo_test_configuration(&self) -> DefaultRunConfiguration {
        DefaultRunConfiguration::Cargo {
            name: "Test".to_owned(),
            command: format!("test --package {} --lib tests", self.cargo_project_name),
            working_directory: self.project_base_path.map(Utf8Path::to_path_buf),
        }
    }

    fn create_wasm_pack_build_configuration(&self) -> DefaultRunConfiguration {
        DefaultRunConfiguration::WasmPack {
            name: "Build".to_owned(),
            working_directory: self.project_base_path.map(Utf8Path::to_path_buf),
        }
    }
}
