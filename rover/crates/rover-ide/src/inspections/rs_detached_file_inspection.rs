//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsDetachedFileInspection.kt

use rover_base::bundle::RsBundle;
use rover_base::vfs::VfsPath;
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;

use crate::framework::action::{ActionContext, LocalQuickFix};
use crate::framework::annotator::ProblemDescriptor;
use crate::inspections::rs_local_inspection_tool::RsLocalInspectionTool;

/// Reports Rust files of a Cargo project that are not included in the module tree of any
/// crate, so that they cannot be analyzed.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsDetachedFileInspection;

/// The prefix of the project property disabling the inspection for a file.
const NOTIFICATION_STATUS_KEY: &str = "org.rust.disableDetachedFileInspection";

impl RsLocalInspectionTool for RsDetachedFileInspection {
    fn short_name(&self) -> &'static str {
        "RsDetachedFile"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.detached.file.display.name", &[])
    }

    fn is_syntax_only(&self) -> bool {
        true
    }

    fn check_file(
        &self,
        db: &RoverDb,
        file: &RsFile,
        is_on_the_fly: bool,
    ) -> Vec<ProblemDescriptor> {
        todo!()
    }
}

/// Whether the inspection has not been disabled for `file` with [`SuppressFix`].
fn is_inspection_enabled(db: &RoverDb, file: &VfsPath) -> bool {
    todo!()
}

/// The key of the project property disabling the inspection for `file`.
fn disabling_key(file: &VfsPath) -> String {
    format!("{NOTIFICATION_STATUS_KEY}{file}")
}

/// Disables the inspection for the file.
struct SuppressFix {
    file: VfsPath,
}

impl LocalQuickFix for SuppressFix {
    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.do.not.show.again", &[])
    }

    fn apply(&self, ctx: &mut ActionContext<'_>) {
        todo!()
    }
}
