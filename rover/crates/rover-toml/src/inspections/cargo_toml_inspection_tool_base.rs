//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/inspections/CargoTomlInspectionToolBase.kt

use rover_base::experiments::RsExperiments;
use rover_base::openapiext::is_feature_enabled;
use rover_db::RoverDb;
use rover_ide::framework::annotator::RsProblemsHolder;

use crate::inspections::toml_local_inspection_tool_base::{
    TomlLocalInspectionToolBase, TomlVisitor,
};
use crate::toml::util::UtilFileIdExt;

/// An inspection of `Cargo.toml` files.
///
/// Implementors forward [`TomlLocalInspectionToolBase::build_visitor_internal`] to
/// [`CargoTomlInspectionToolBase::build_cargo_toml_visitor_internal`].
pub trait CargoTomlInspectionToolBase: TomlLocalInspectionToolBase {
    /// Whether the inspection needs the local crates.io index, so it is disabled unless
    /// [`RsExperiments::CRATES_LOCAL_INDEX`] is enabled.
    fn requires_local_crate_index(&self) -> bool {
        false
    }

    fn build_cargo_toml_visitor<'a>(
        &'a self,
        holder: &'a mut RsProblemsHolder<'_>,
    ) -> Box<dyn TomlVisitor + 'a>;

    fn build_cargo_toml_visitor_internal<'a>(
        &'a self,
        db: &RoverDb,
        holder: &'a mut RsProblemsHolder<'_>,
        _is_on_the_fly: bool,
    ) -> Option<Box<dyn TomlVisitor + 'a>> {
        if self.requires_local_crate_index()
            && !is_feature_enabled(RsExperiments::CRATES_LOCAL_INDEX)
        {
            return None;
        }
        if !holder.file_id().is_cargo_toml(db) {
            return None;
        }
        Some(self.build_cargo_toml_visitor(holder))
    }
}
