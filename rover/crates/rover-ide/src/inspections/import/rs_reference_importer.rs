//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/import/RsReferenceImporter.kt

use parking_lot::RwLock;
use rover_base::settings::RsCodeInsightSettings;
use rover_base::text::TextSize;
use rover_core::psi::rs_file::RsFileBase;
use rover_db::RoverDb;

use crate::framework::{ActionContext, Editor};

/// Imports the item an unresolved reference at the caret refers to, if there is only one
/// candidate, IntelliJ-Rust's `ReferenceImporter`.
pub struct RsReferenceImporter;

/// The import computed by [`RsReferenceImporter::compute_auto_import_at_offset`]. Applying it
/// returns whether the import was done.
pub type AutoImportAction = Box<dyn FnOnce(&mut ActionContext<'_>) -> bool>;

impl RsReferenceImporter {
    pub fn auto_import_reference_at_cursor(
        &self,
        _db: &RoverDb,
        _editor: &Editor,
        _file: &RsFileBase,
    ) -> bool {
        false
    }

    /// The import of the only candidate for the reference at `offset`, `None` if the reference
    /// is resolved, ignored, or has no or several candidates.
    pub fn compute_auto_import_at_offset(
        &self,
        db: &RoverDb,
        file: &RsFileBase,
        offset: TextSize,
        allow_caret_near_reference: bool,
    ) -> Option<AutoImportAction> {
        todo!()
    }

    pub fn is_add_unambiguous_imports_on_the_fly_enabled(
        &self,
        db: &RoverDb,
        file: &RsFileBase,
    ) -> bool {
        file.as_file().is_some()
            && db
                .service::<RwLock<RsCodeInsightSettings>>()
                .read()
                .add_unambiguous_imports_on_the_fly
    }
}
