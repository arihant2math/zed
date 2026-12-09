//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/actions/RustfmtFileAction.kt

use std::sync::Arc;

use indexmap::IndexMap;
use rover_base::notifications::NotificationSink;
use rover_cargo::project::model::CargoProject;
use rover_cargo::project::settings::{
    RustProjectSettingsService, RustfmtProjectSettingsService, toolchain,
};
use rover_cargo::toolchain::tools::{
    RsTool, Rustfmt, RustfmtArgs, RustfmtExt, RustfmtProject, Rustup,
};
use rover_core::psi::ext::RsElementPsiElementExt;
use rover_core::psi::rs_file::{RsFile, is_rust_file};
use rover_db::RoverDb;
use rover_db::edit::text_diff;

use crate::framework::editor::Editor;

/// Reformats the file of an editor with rustfmt.
#[derive(Debug, Clone, Copy, Default)]
pub struct RustfmtFileAction;

impl RustfmtFileAction {
    /// Whether the action is enabled: the file of `editor` is a local Rust file of a Cargo
    /// project and there is a toolchain to run rustfmt with.
    pub fn update(&self, db: &RoverDb, editor: &Editor) -> bool {
        self.get_context(db, editor).is_some()
    }

    /// Replaces the text of the document of `editor` with the text formatted by rustfmt.
    /// Missing rustfmt and failures are reported to `notifications`.
    pub fn action_performed(
        &self,
        db: &RoverDb,
        editor: &mut Editor,
        notifications: &dyn NotificationSink,
    ) {
        let Some((cargo_project, rustfmt)) = self.get_context(db, editor) else {
            return;
        };
        let Some(formatted_text) = self.reformat_document_and_get_text(
            db,
            &cargo_project,
            &rustfmt,
            editor,
            notifications,
        ) else {
            return;
        };
        let edit = text_diff(editor.text(), &formatted_text);
        editor
            .apply_edit(&edit)
            .expect("invariant: a diff of the current text applies to it");
    }

    fn reformat_document_and_get_text(
        &self,
        db: &RoverDb,
        cargo_project: &CargoProject,
        rustfmt: &Rustfmt,
        editor: &Editor,
        notifications: &dyn NotificationSink,
    ) -> Option<String> {
        if Rustup::check_need_install_rustfmt(
            Some(rustfmt.toolchain()),
            cargo_project.working_directory(),
            notifications,
        ) {
            return None;
        }
        let path = db.file_path(editor.file_id())?;
        let settings = db.service::<RustfmtProjectSettingsService>();
        let settings = RustfmtArgs {
            additional_arguments: settings.additional_arguments(),
            channel: settings.channel(),
            envs: settings.envs().into_iter().collect::<IndexMap<_, _>>(),
        };
        let rustc_version = cargo_project
            .rustc_info()
            .and_then(|info| info.version.as_ref());
        let edition = RsFile::from_file_id(db, editor.file_id())
            .and_then(|file| file.edition(db))
            .unwrap_or_default();
        let project = RustfmtProject {
            working_directory: cargo_project.working_directory(),
            rustc_version,
        };
        rustfmt.reformat_document_text_or_null(
            project,
            &settings,
            edition,
            &path,
            editor.text(),
            notifications,
        )
    }

    fn get_context(&self, db: &RoverDb, editor: &Editor) -> Option<(Arc<CargoProject>, Rustfmt)> {
        let rustfmt = toolchain(&db.service::<RustProjectSettingsService>())?.rustfmt();
        let file = db.file_path(editor.file_id())?;
        if !(file.is_local() && is_rust_file(&file)) {
            return None;
        }
        let cargo_project = db.cargo_projects()?.find_project_for_file(&file)?;
        Some((cargo_project, rustfmt))
    }
}
