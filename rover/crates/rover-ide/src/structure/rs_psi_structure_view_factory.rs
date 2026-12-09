//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/structure/RsPsiStructureViewFactory.kt

use rover_core::psi::rs_file::RsFileBase;

use crate::framework::Editor;
use crate::structure::RsStructureViewModel;

/// Creates the structure view of Rust files.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct RsPsiStructureViewFactory;

impl RsPsiStructureViewFactory {
    pub fn get_structure_view_builder(&self, psi_file: RsFileBase) -> RsStructureViewBuilder {
        RsStructureViewBuilder {
            rust_file: psi_file,
        }
    }
}

/// Creates the structure view model of a file once an editor for it is known.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsStructureViewBuilder {
    rust_file: RsFileBase,
}

impl RsStructureViewBuilder {
    pub fn create_structure_view_model(&self, editor: Option<&Editor>) -> RsStructureViewModel {
        RsStructureViewModel::new(editor, self.rust_file.clone(), true)
    }
}
