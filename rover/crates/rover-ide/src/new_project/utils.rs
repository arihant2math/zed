//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/newProject/Utils.kt

use camino::{Utf8Path, Utf8PathBuf};
use rover_base::cancel::CancellationToken;
use rover_base::openapiext::RsProcessResult;
use rover_cargo::toolchain::tools::cargo::{Cargo, CargoProjectContext, GeneratedFilesHolder};

use super::rs_project_template::{RsProjectTemplate, RsProjectTemplateKind};

/// A file the client should open after a project has been generated.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FileToOpen {
    pub path: Utf8PathBuf,
    pub focus: bool,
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
