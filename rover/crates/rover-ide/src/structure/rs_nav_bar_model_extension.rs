//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/structure/RsNavBarModelExtension.kt

use rover_base::constants::RsLanguage;
use rover_base::icons::RsIcon;
use rover_core::psi::element::AnyRsElement;
use rover_core::psi::rs_file::RsFileBase;
use rover_db::RoverDb;

use crate::framework::Editor;
use crate::structure::RsStructureViewModel;

/// Shows nav bar for items from structure view [`RsStructureViewModel`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct RsNavBarModelExtension;

impl RsNavBarModelExtension {
    pub fn language(&self) -> RsLanguage {
        RsLanguage
    }

    pub fn create_model(
        &self,
        file: &RsFileBase,
        editor: Option<&Editor>,
    ) -> Option<RsStructureViewModel> {
        match file {
            RsFileBase::File(_) => Some(RsStructureViewModel::new(editor, file.clone(), false)),
            RsFileBase::CodeFragment(_) => None,
        }
    }

    pub fn get_presentable_text(&self, db: &RoverDb, item: &AnyRsElement) -> Option<String> {
        todo!()
    }

    /// The element at the caret of `editor` shown as the last nav bar item, or `None` if it has
    /// no breadcrumb: then the platform would fall back to the text of the element, which we
    /// want to avoid.
    pub fn get_leaf_element(
        &self,
        db: &RoverDb,
        file: &RsFileBase,
        editor: &Editor,
    ) -> Option<AnyRsElement> {
        todo!()
    }

    /// The icon of `obj`; for associated items it is computed without name resolution to keep
    /// the nav bar responsive.
    pub fn get_icon(&self, db: &RoverDb, obj: &AnyRsElement) -> Option<RsIcon> {
        todo!()
    }
}
