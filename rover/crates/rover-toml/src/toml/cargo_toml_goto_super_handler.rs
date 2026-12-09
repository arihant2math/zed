//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/CargoTomlGotoSuperHandler.kt

use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_core::psi::ext::RsElementFileIdExt;
use rover_db::RoverDb;
use rover_ide::framework::{Editor, NavigationTarget};
use rover_ide::navigation::goto::GotoSuperAction;

use crate::toml::util::toml_plugin_is_abi_compatible;

/// Provides navigation from a package `Cargo.toml` to the workspace `Cargo.toml`, in addition to
/// [`rover_ide::navigation::goto::RsGotoSuperHandler`].
#[derive(Debug, Clone, Copy, Default)]
pub struct CargoTomlGotoSuperHandler;

impl CargoTomlGotoSuperHandler {
    pub fn is_valid_for(&self, db: &RoverDb, file_id: FileId) -> bool {
        toml_plugin_is_abi_compatible()
            && db
                .file_path(file_id)
                .is_some_and(|path| path.extension() == Some("toml"))
    }

    pub fn invoke(&self, db: &RoverDb, editor: &Editor) -> GotoSuperAction {
        match goto_super_target(db, editor.file_id()) {
            Some(target) => GotoSuperAction::Navigate(target),
            None => GotoSuperAction::None,
        }
    }
}

fn goto_super_target(db: &RoverDb, file_id: FileId) -> Option<NavigationTarget> {
    let path = db.file_path(file_id)?;
    if !path.name().eq_ignore_ascii_case("cargo.toml") {
        return None;
    }
    let package = file_id.find_cargo_package(db)?;
    let manifest_path = path.join(package.workspace().manifest_path().as_str());
    let manifest = db.vfs().find_file(&manifest_path)?;
    let length = TextSize::from(u32::try_from(manifest.length()).unwrap_or(u32::MAX));
    Some(NavigationTarget::new(
        manifest.file_id(),
        TextRange::up_to(length),
        manifest.name(),
    ))
}
