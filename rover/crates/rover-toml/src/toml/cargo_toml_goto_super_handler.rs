//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/CargoTomlGotoSuperHandler.kt

use rover_base::ids::FileId;
use rover_db::RoverDb;
use rover_ide::framework::{Editor, NavigationTarget};
use rover_ide::navigation::goto::GotoSuperAction;

/// Provides navigation from a package `Cargo.toml` to the workspace `Cargo.toml`, in addition to
/// [`rover_ide::navigation::goto::RsGotoSuperHandler`].
#[derive(Debug, Clone, Copy, Default)]
pub struct CargoTomlGotoSuperHandler;

impl CargoTomlGotoSuperHandler {
    pub fn is_valid_for(&self, db: &RoverDb, file_id: FileId) -> bool {
        todo!()
    }

    pub fn invoke(&self, db: &RoverDb, editor: &Editor) -> GotoSuperAction {
        match goto_super_target(db, editor.file_id()) {
            Some(target) => GotoSuperAction::Navigate(target),
            None => GotoSuperAction::None,
        }
    }
}

fn goto_super_target(db: &RoverDb, file_id: FileId) -> Option<NavigationTarget> {
    todo!()
}
