//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/actions/RsCreateFileAction.kt
//!
//! Creating files, crates and projects: `rover/createFile`, `rover/createCrate` and
//! `rover/newProject/*`.

use camino::Utf8Path;
use rover_base::vfs::VfsPath;
use rover_db::edit::{FileSystemEdit, WorkspaceEdit};
use rover_ide::new_project::{RsCustomTemplate, RsPackageNameValidator, RsProjectTemplate};
use rover_syntax::names_validator::RsNamesValidator;

use crate::convert;
use crate::handlers::{Edited, ExclusiveContext, Handled, LspError, SlowContext, SyncContext};
use crate::protocol::{
    CreateCrate, CreateCrateParams, CreateCrateResult, CreateFileParams,
    CreateFileResult, EmptyParams, InstallCargoGenerate, InstallCargoGenerateParams,
    NewProjectCreate, NewProjectCreateResult, NewProjectParams, NewProjectTemplates,
    NewProjectTemplatesResult, NewProjectValidate, NewProjectValidateResult, ProjectTemplate,
    ProjectTemplateKind,
};

/// The id of a template given by its repository URL.
pub const CUSTOM_TEMPLATE_ID: &str = "custom";

/// The built-in templates and their ids.
pub fn builtin_templates() -> [(&'static str, RsProjectTemplate); 4] {
    [
        ("bin", RsProjectTemplate::cargo_binary_template()),
        ("lib", RsProjectTemplate::cargo_library_template()),
        ("proc-macro", RsProjectTemplate::proc_macro_template()),
        ("wasm-pack", RsProjectTemplate::wasm_pack_template()),
    ]
}

/// The template of `rover/newProject/*` parameters.
pub fn template(params: &NewProjectParams) -> Result<RsProjectTemplate, String> {
    if params.template_id == CUSTOM_TEMPLATE_ID {
        let url = params.custom_url.as_deref().map(str::trim).unwrap_or("");
        if url.is_empty() {
            return Err("Template URL is empty".to_owned());
        }
        return Ok(RsProjectTemplate::custom(url, url));
    }
    builtin_templates()
        .into_iter()
        .find(|(id, _)| *id == params.template_id)
        .map(|(_, template)| template)
        .ok_or_else(|| format!("Unknown template `{}`", params.template_id))
}

pub fn default_templates(
    detected_toolchain: Option<String>,
    cargo_generate_installed: bool,
) -> NewProjectTemplatesResult {
    let templates = builtin_templates()
        .into_iter()
        .map(|(id, template)| {
            let url = template.as_custom().map(|custom| custom.url().to_owned());
            ProjectTemplate {
                id: id.to_owned(),
                name: template.name,
                kind: if url.is_some() {
                    ProjectTemplateKind::Custom
                } else {
                    ProjectTemplateKind::Generic
                },
                is_default: true,
                url,
            }
        })
        .collect();
    NewProjectTemplatesResult {
        templates,
        cargo_generate_installed,
        detected_toolchain,
    }
}

fn invalid(error: String) -> NewProjectValidateResult {
    NewProjectValidateResult {
        valid: false,
        error: Some(error),
        need_install_cargo_generate: false,
    }
}

/// Validates the settings of a new project, IntelliJ-Rust's `RsNewProjectPanel.validateSettings`.
pub fn validate_project(
    params: &NewProjectParams,
    cargo_generate_installed: bool,
) -> NewProjectValidateResult {
    let template = match template(params) {
        Ok(template) => template,
        Err(error) => return invalid(error),
    };
    let name = params.project_name.trim();
    if name.is_empty() {
        return invalid("Project name can't be empty".to_owned());
    }
    if let Some(error) = template.validate_project_name(name) {
        return invalid(error);
    }
    let parent = Utf8Path::new(params.parent_dir.trim());
    if !parent.is_dir() {
        return invalid(format!("Directory `{parent}` does not exist"));
    }
    let directory = parent.join(name);
    let not_empty = directory
        .read_dir()
        .is_ok_and(|mut entries| entries.next().is_some());
    if directory.is_file() || not_empty {
        return invalid(format!("Directory `{directory}` already exists and is not empty"));
    }
    if let Some(toolchain) = params
        .toolchain_path
        .as_deref()
        .map(str::trim)
        .filter(|path| !path.is_empty())
        && !has_executable(Utf8Path::new(toolchain), "cargo")
    {
        return invalid("Invalid toolchain location: can't find Cargo".to_owned());
    }
    if template.as_custom().is_some() && !cargo_generate_installed {
        return NewProjectValidateResult {
            valid: false,
            error: Some(
                "cargo-generate is needed to create a project from a custom template".to_owned(),
            ),
            need_install_cargo_generate: true,
        };
    }
    NewProjectValidateResult {
        valid: true,
        error: None,
        need_install_cargo_generate: false,
    }
}

/// Whether the toolchain directory contains the executable `name`.
pub fn has_executable(directory: &Utf8Path, name: &str) -> bool {
    let file = if cfg!(windows) {
        directory.join(format!("{name}.exe"))
    } else {
        directory.join(name)
    };
    file.is_file()
}

/// The URL of the repository of a custom template, `None` for the ones of `cargo init`.
pub fn template_url(template: &RsProjectTemplate) -> Option<&str> {
    template.as_custom().map(RsCustomTemplate::url)
}

pub(crate) fn templates(
    cx: &SyncContext<'_>,
    _params: EmptyParams,
) -> Handled<NewProjectTemplates> {
    Ok(cx.hooks.new_project_templates(cx.db))
}

pub(crate) fn validate(
    cx: &SlowContext<'_>,
    params: NewProjectParams,
) -> Handled<NewProjectValidate> {
    Ok(cx.hooks.validate_new_project(&params))
}

pub(crate) fn create_project(
    cx: &SlowContext<'_>,
    params: NewProjectParams,
) -> Handled<NewProjectCreate> {
    let validation = cx.hooks.validate_new_project(&params);
    if !validation.valid {
        return Err(LspError::request_failed(validation.error.unwrap_or_default()).into());
    }
    let created_path = cx
        .hooks
        .create_new_project(&params)
        .map_err(LspError::request_failed)?;
    Ok(NewProjectCreateResult { created_path })
}

pub(crate) fn install_cargo_generate(
    cx: &SlowContext<'_>,
    params: InstallCargoGenerateParams,
) -> Handled<InstallCargoGenerate> {
    Ok(cx
        .hooks
        .install_cargo_generate(params.toolchain_path.as_deref()))
}

/// Validates the name of a new Rust file, returning the file name with its extension.
pub fn rust_file_name(name: &str, attach: bool) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("File name can't be empty".to_owned());
    }
    if name.contains(['/', '\\']) {
        return Err("File name can't contain path separators".to_owned());
    }
    let stem = name.strip_suffix(".rs").unwrap_or(name);
    if stem.is_empty() {
        return Err("File name can't be empty".to_owned());
    }
    if attach && !RsNamesValidator::is_identifier(stem) {
        return Err(format!("`{stem}` is not a valid module name"));
    }
    Ok(format!("{stem}.rs"))
}

pub(crate) fn create_file(
    cx: &ExclusiveContext<'_>,
    params: CreateFileParams,
) -> anyhow::Result<Edited<CreateFileResult>> {
    let rejected = |error: String| {
        Ok(Edited::Immediate(CreateFileResult {
            created_uri: None,
            validation_error: Some(error),
        }))
    };
    let directory = convert::vfs_path(&params.directory_uri)?;
    let file_name = match rust_file_name(&params.name, params.attach_to_module) {
        Ok(file_name) => file_name,
        Err(error) => return rejected(error),
    };
    let path = directory.join(&file_name);
    let exists = cx.db().vfs().find_file(&path).is_some()
        || path.as_local().is_some_and(|path| path.exists());
    if exists {
        return rejected(format!("File `{file_name}` already exists"));
    }
    let mut edit = if params.attach_to_module {
        let module_name = file_name.trim_end_matches(".rs");
        match cx.hooks.attach_module(cx.sandbox, &directory, module_name) {
            Ok(edit) => edit,
            Err(error) => return rejected(error),
        }
    } else {
        WorkspaceEdit::new()
    };
    edit.add_file_system_edit(FileSystemEdit::Create {
        path: path.clone(),
        text: String::new(),
    });
    let created_uri = convert::url(&path)?;
    Ok(Edited::ApplyEdit {
        edit: convert::workspace_edit(cx.db(), &edit)?,
        label: Some("Create Rust file".to_owned()),
        applied: CreateFileResult {
            created_uri: Some(created_uri),
            validation_error: None,
        },
        rejected: CreateFileResult {
            created_uri: None,
            validation_error: Some("The editor did not create the file".to_owned()),
        },
    })
}

/// Validates the settings of a new crate, IntelliJ-Rust's `CargoNewCrateDialog`.
pub fn validate_crate(parent: &VfsPath, name: &str, binary: bool) -> Result<(), String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Crate name can't be empty".to_owned());
    }
    if let Some(error) = RsPackageNameValidator::validate(name, binary) {
        return Err(error);
    }
    let Some(parent) = parent.as_local() else {
        return Err("The parent directory is not a local directory".to_owned());
    };
    if !parent.is_dir() {
        return Err(format!("Directory `{parent}` does not exist"));
    }
    if parent.join(name).exists() {
        return Err(format!("Directory `{name}` already exists"));
    }
    Ok(())
}

pub(crate) fn create_crate(
    cx: &SyncContext<'_>,
    params: CreateCrateParams,
) -> Handled<CreateCrate> {
    let parent = convert::vfs_path(&params.parent_directory_uri)?;
    if let Err(error) = validate_crate(&parent, &params.crate_name, params.binary) {
        return Ok(CreateCrateResult {
            valid: false,
            error: Some(error),
            created_manifest_uri: None,
        });
    }
    if params.validate_only {
        return Ok(CreateCrateResult {
            valid: true,
            error: None,
            created_manifest_uri: None,
        });
    }
    Ok(cx
        .hooks
        .create_crate(cx.db, &parent, params.crate_name.trim(), params.binary))
}
