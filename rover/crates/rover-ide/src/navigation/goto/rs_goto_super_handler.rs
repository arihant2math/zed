//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/navigation/goto/RsGotoSuperHandler.kt

use rover_base::ids::FileId;
use rover_db::RoverDb;

use rover_core::psi::element::PsiElement;
use rover_core::psi::rs_file::RsFile;

use crate::framework::{Editor, NavigationTarget};

/// What "go to super" does for the targets found at the caret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GotoSuperAction {
    /// There is nothing to navigate to.
    None,
    Navigate(NavigationTarget),
    /// The user has to choose one of the targets.
    Choose {
        title: String,
        targets: Vec<NavigationTarget>,
    },
}

/// Navigates from an associated item of an impl to the item of the trait, from a module
/// declaration to its parent module and from a file to the declarations of its module.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsGotoSuperHandler;

impl RsGotoSuperHandler {
    pub fn start_in_write_action(&self) -> bool {
        false
    }

    pub fn is_valid_for(&self, db: &RoverDb, file_id: FileId) -> bool {
        RsFile::from_file_id(db, file_id).is_some()
    }

    pub fn invoke(&self, db: &RoverDb, editor: &Editor) -> GotoSuperAction {
        todo!()
    }
}

/// The targets of "go to super" at `source`.
pub fn goto_super_targets(db: &RoverDb, source: &impl PsiElement) -> Vec<NavigationTarget> {
    todo!()
}
