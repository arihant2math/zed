//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/actions/RustfmtFileAction.kt

use std::sync::Arc;

use rover_base::notifications::NotificationSink;
use rover_cargo::project::model::CargoProject;
use rover_cargo::toolchain::tools::Rustfmt;
use rover_db::RoverDb;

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
        todo!()
    }

    fn reformat_document_and_get_text(
        &self,
        db: &RoverDb,
        cargo_project: &CargoProject,
        rustfmt: &Rustfmt,
        editor: &Editor,
        notifications: &dyn NotificationSink,
    ) -> Option<String> {
        todo!()
    }

    fn get_context(&self, db: &RoverDb, editor: &Editor) -> Option<(Arc<CargoProject>, Rustfmt)> {
        todo!()
    }
}
