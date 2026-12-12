//! New projects, crates and files.

use std::sync::Arc;

use camino::Utf8Path;
use parking_lot::Mutex;
use rover_base::cancel::CancellationToken;
use rover_base::openapiext::command_line_ext::{ProcessListener, ProcessOutputType};
use rover_base::vfs::VfsPath;
use rover_cargo::project::settings::RustProjectSettingsService;
use rover_cargo::toolchain::tools::{CargoExt, NoCargoProjectContext};
use rover_cargo::toolchain::{RsToolchainBase, get_toolchain, suggest};
use rover_db::RoverDb;
use rover_db::edit::WorkspaceEdit;
use rover_ide::actions::RsCreateCrateAction;
use rover_ide::framework::refactoring::{
    CargoNewCrateData, CargoNewCrateSettings, CargoNewCrateUi,
};
use rover_ide::refactoring::move_::get_owning_mod_at_default_location;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::text_edit::TextEdit;

use crate::convert;
use crate::engine::analysis::rust_root;
use crate::handlers::creation::{self, template_url};
use crate::protocol::{
    CreateCrateResult, InstallCargoGenerateResult, NewProjectParams, NewProjectTemplatesResult,
    NewProjectValidateResult,
};

/// The toolchain in `path`, or the one found on the system.
fn toolchain_at(path: Option<&str>) -> Option<Arc<dyn RsToolchainBase>> {
    match path.map(str::trim).filter(|path| !path.is_empty()) {
        Some(path) => get_toolchain(Utf8Path::new(path)),
        None => suggest(),
    }
}

fn cargo_generate_installed(toolchain: Option<&Arc<dyn RsToolchainBase>>) -> bool {
    toolchain.is_some_and(|toolchain| {
        !toolchain
            .cargo_or_wrapper(None)
            .check_need_install_cargo_generate()
    })
}

pub fn templates(db: &RoverDb) -> NewProjectTemplatesResult {
    let toolchain = db
        .try_service::<RustProjectSettingsService>()
        .and_then(|settings| settings.toolchain())
        .or_else(suggest);
    creation::default_templates(
        toolchain
            .as_ref()
            .map(|toolchain| toolchain.location().to_string()),
        cargo_generate_installed(toolchain.as_ref()),
    )
}

pub fn validate(params: &NewProjectParams) -> NewProjectValidateResult {
    let toolchain = toolchain_at(params.toolchain_path.as_deref());
    let needs_cargo_generate =
        creation::template(params).is_ok_and(|template| template.as_custom().is_some());
    let installed = needs_cargo_generate && cargo_generate_installed(toolchain.as_ref());
    let result = creation::validate_project(params, installed || !needs_cargo_generate);
    if result.valid && toolchain.is_none() {
        return NewProjectValidateResult {
            valid: false,
            error: Some("No Rust toolchain found".to_owned()),
            need_install_cargo_generate: false,
        };
    }
    result
}

/// Creates the project with `cargo init` or `cargo generate`.
pub fn create(params: &NewProjectParams) -> Result<String, String> {
    let template = creation::template(params)?;
    let toolchain =
        toolchain_at(params.toolchain_path.as_deref()).ok_or("No Rust toolchain found")?;
    let name = params.project_name.trim();
    let directory = Utf8Path::new(params.parent_dir.trim()).join(name);
    std::fs::create_dir_all(&directory)
        .map_err(|error| format!("Cannot create `{directory}`: {error}"))?;
    let cargo = toolchain.cargo_or_wrapper(Some(&directory));
    let owner = CancellationToken::never();
    let created = match template_url(&template) {
        Some(url) => cargo.generate(&NoCargoProjectContext, &owner, &directory, name, url, None),
        None => cargo.init(
            &NoCargoProjectContext,
            &owner,
            &directory,
            name,
            template.is_binary,
            None,
        ),
    };
    created.map_err(|error| error.to_string())?;
    Ok(directory.into_string())
}

/// Collects the error output of a process.
#[derive(Default)]
struct StderrCollector {
    stderr: Mutex<String>,
}

impl ProcessListener for StderrCollector {
    fn on_text_available(&self, text: &str, output_type: ProcessOutputType) {
        if output_type == ProcessOutputType::Stderr {
            self.stderr.lock().push_str(text);
        }
    }
}

pub fn install_cargo_generate(toolchain_path: Option<&str>) -> InstallCargoGenerateResult {
    let Some(toolchain) = toolchain_at(toolchain_path) else {
        return InstallCargoGenerateResult {
            success: false,
            stderr: Some("No Rust toolchain found".to_owned()),
        };
    };
    let collector = StderrCollector::default();
    let installed = toolchain
        .cargo_or_wrapper(None)
        .install_cargo_generate(&CancellationToken::never(), &collector);
    let stderr = collector.stderr.into_inner();
    match installed {
        Ok(()) if cargo_generate_installed(Some(&toolchain)) => InstallCargoGenerateResult {
            success: true,
            stderr: None,
        },
        Ok(()) => InstallCargoGenerateResult {
            success: false,
            stderr: Some(stderr),
        },
        Err(error) => InstallCargoGenerateResult {
            success: false,
            stderr: Some(if stderr.is_empty() {
                error.to_string()
            } else {
                stderr
            }),
        },
    }
}

/// Answers the dialog of `RsCreateCrateAction` with the settings of the request.
struct CrateSettings(CargoNewCrateSettings);

impl CargoNewCrateUi for CrateSettings {
    fn select_cargo_crate_settings(
        &mut self,
        _data: CargoNewCrateData,
    ) -> Option<CargoNewCrateSettings> {
        Some(self.0.clone())
    }
}

pub fn create_crate(db: &RoverDb, parent: &VfsPath, name: &str, binary: bool) -> CreateCrateResult {
    let failed = |error: String| CreateCrateResult {
        valid: false,
        error: Some(error),
        created_manifest_uri: None,
    };
    db.vfs().refresh(parent);
    let mut ui = CrateSettings(CargoNewCrateSettings {
        binary,
        crate_name: name.to_owned(),
    });
    match RsCreateCrateAction.action_performed(db, Some(parent), &mut ui) {
        Ok(Some(manifest)) => match convert::url(&VfsPath::new_local(&manifest)) {
            Ok(uri) => CreateCrateResult {
                valid: true,
                error: None,
                created_manifest_uri: Some(uri),
            },
            Err(error) => failed(format!("{error:#}")),
        },
        Ok(None) => failed("Cannot create the crate: no Rust toolchain or directory".to_owned()),
        Err(error) => failed(format!("{error:#}")),
    }
}

/// `mod name;` in the module owning `directory`: its `mod.rs` or sibling `<directory>.rs`, or
/// the crate root in it.
pub fn attach_module(
    db: &RoverDb,
    directory: &VfsPath,
    name: &str,
) -> Result<WorkspaceEdit, String> {
    let owner = get_owning_mod_at_default_location(db, directory)
        .and_then(|file| file.file_id())
        .or_else(|| {
            ["lib.rs", "main.rs"].into_iter().find_map(|root| {
                let path = directory.join(root);
                let file_id = db.vfs().file_id(&path)?;
                let projects = db.cargo_projects()?;
                let is_crate_root = projects.all_projects().iter().any(|project| {
                    project
                        .workspace()
                        .is_some_and(|workspace| workspace.is_crate_root(&path))
                });
                is_crate_root.then_some(file_id)
            })
        })
        .ok_or("Cannot find the module owning the directory")?;
    let root = rust_root(db, owner).ok_or("The owning module is not a Rust file")?;
    let declaration = format!("mod {name};\n");
    let last_module = root
        .children()
        .filter(|child| SyntaxKind::from_raw(child.kind()) == Some(SyntaxKind::MOD_DECL_ITEM))
        .last();
    let edit = match last_module {
        Some(module) => TextEdit::insert(
            module.text_range().end(),
            format!("\n{}", declaration.trim_end()),
        ),
        None => TextEdit::insert(0.into(), format!("{declaration}\n")),
    };
    let mut workspace_edit = WorkspaceEdit::new();
    workspace_edit
        .add_text_edit(owner, edit)
        .map_err(|error| error.to_string())?;
    Ok(workspace_edit)
}
