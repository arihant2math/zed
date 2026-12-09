//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsDetachedFileInspection.kt

use parking_lot::Mutex;
use rover_base::bundle::RsBundle;
use rover_base::vfs::VfsPath;
use rover_cargo::project::model::impl_::CargoSettingsFilesService;
use rover_core::psi::element::PsiElement;
use rover_core::psi::ext::RsElementExt;
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;
use rustc_hash::FxHashSet;
use std::sync::Arc;

use crate::fixes::attach_file_to_module_fix::AttachFileToModuleFix;
use crate::fixes::reload_project_quick_fix::ReloadProjectQuickFix;
use crate::framework::action::{ActionContext, LocalQuickFix};
use crate::framework::annotator::{ProblemDescriptor, ProblemHighlightType};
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
        let Some(path) = file.path(db) else {
            return Vec::new();
        };

        if !is_inspection_enabled(db, &path) {
            return Vec::new();
        }

        let Some(cargo_projects) = db.cargo_projects() else {
            return Vec::new();
        };
        if !cargo_projects.initialized() {
            return Vec::new();
        }

        // Handled by `NoCargoProjectNotificationProvider`
        let Some(cargo_project) = cargo_projects.find_project_for_file(&path) else {
            return Vec::new();
        };
        if cargo_project.workspace().is_none() {
            return Vec::new();
        }

        if file.crate_root(db).is_some() {
            return Vec::new();
        }
        let Some(package) = cargo_projects.find_package_for_file(&path) else {
            return Vec::new();
        };
        let implicit_targets =
            CargoSettingsFilesService::collect_implicit_targets(db.vfs(), &package);
        let main_fix: Option<Box<dyn LocalQuickFix>> = if implicit_targets.contains(&path) {
            Some(Box::new(ReloadProjectQuickFix))
        } else {
            AttachFileToModuleFix::create_if_compatible(db, file)
                .map(|fix| Box::new(fix) as Box<dyn LocalQuickFix>)
        };
        let fixes = main_fix
            .into_iter()
            .chain([Box::new(SuppressFix { file: path }) as Box<dyn LocalQuickFix>])
            .collect();

        let mut problem = ProblemDescriptor::new(
            file.text_range(),
            RsBundle::message(
                "inspection.message.file.not.included.in.module.tree.analysis.not.available",
                &[],
            ),
            ProblemHighlightType::Warning,
            fixes,
        );
        problem.element = Some(file.node_key());
        problem.is_on_the_fly = is_on_the_fly;
        vec![problem]
    }
}

/// The files the inspection has been disabled for, the project properties
/// [`NOTIFICATION_STATUS_KEY`] of the files.
#[derive(Debug, Default)]
struct DisabledDetachedFiles {
    keys: Mutex<FxHashSet<String>>,
}

/// Whether the inspection has not been disabled for `file` with [`SuppressFix`].
fn is_inspection_enabled(db: &RoverDb, file: &VfsPath) -> bool {
    db.try_service::<DisabledDetachedFiles>()
        .is_none_or(|disabled| !disabled.keys.lock().contains(&disabling_key(file)))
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
        let disabled = ctx
            .db
            .service_or_register(|| Arc::new(DisabledDetachedFiles::default()));
        disabled.keys.lock().insert(disabling_key(&self.file));
    }
}
