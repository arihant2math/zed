//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/annotator/RsExternalLinterPass.kt

use std::sync::LazyLock;

use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

use rover_base::cancel::{CancellationToken, Cancelled};
use rover_base::ids::FileId;
use rover_base::text::TextRange;
use rover_cargo::project::settings::{
    RsExternalLinterProjectSettingsService, RustProjectSettingsService, toolchain,
};
use rover_cargo::project::workspace::PackageOrigin;
use rover_cargo::toolchain::impl_::rustc_message::Applicability;
use rover_cargo::toolchain::tools::cargo::CargoCheckArgs;
use rover_core::psi::ext::rs_element::RsElementExt;
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;

use crate::annotator::rs_external_linter_utils::{
    RsExternalLinterLazyResult, RsExternalLinterResult, RsExternalLinterUtils,
    RsExternalLinterUtilsExt, create_disposable_on_any_psi_change,
};
use crate::framework::annotator::Annotation;

/// Highlights a file of a workspace package with the messages of the external linter (`cargo
/// check` or `cargo clippy`) when it runs on the fly.
pub struct RsExternalLinterPass {
    file_id: FileId,
    highlights: Vec<Annotation>,
    annotation_info: Option<RsExternalLinterLazyResult>,
    /// Cancelled when the PSI changes, which makes the linter result outdated.
    disposable: CancellationToken,
}

impl RsExternalLinterPass {
    pub fn new(file_id: FileId) -> RsExternalLinterPass {
        RsExternalLinterPass {
            file_id,
            highlights: Vec::new(),
            annotation_info: None,
            disposable: CancellationToken::never(),
        }
    }

    pub fn file_id(&self) -> FileId {
        self.file_id
    }

    /// Starts the lazy linter run for the Cargo target of the file.
    pub fn do_collect_information(&mut self, db: &RoverDb) {
        self.highlights.clear();
        let Some(file) = RsFile::from_file_id(db, self.file_id) else {
            return;
        };
        if !is_annotation_pass_enabled(db) {
            return;
        }

        let Some(cargo_target) = file.containing_cargo_target(db) else {
            return;
        };
        let package = cargo_target.pkg();
        if package.origin() != PackageOrigin::Workspace {
            return;
        }

        self.disposable = create_disposable_on_any_psi_change(db);

        let settings = db.service::<RsExternalLinterProjectSettingsService>();
        let args = CargoCheckArgs::for_target(
            &cargo_target,
            settings.tool(),
            &settings.additional_arguments(),
            settings.channel(),
            settings.envs(),
        );
        let Some(toolchain) = toolchain(&db.service::<RustProjectSettingsService>()) else {
            return;
        };
        self.annotation_info = Some(RsExternalLinterUtils::check_lazily(
            db,
            toolchain,
            self.disposable.clone(),
            package.workspace().content_root(),
            args,
        ));
    }

    /// The result of the linter run, running the linter if it has not run yet. Must be called
    /// out of any database snapshot.
    pub fn annotation_result(&self) -> Option<&RsExternalLinterResult> {
        self.annotation_info
            .as_deref()
            .and_then(|info| LazyLock::force(info).as_ref())
    }

    /// The highlights replacing the external linter highlights of the whole file, or `None`
    /// when the PSI changed since the linter started and its result is outdated.
    pub fn do_apply_information_to_editor(&mut self, db: &RoverDb) -> Option<Vec<Annotation>> {
        let file = RsFile::from_file_id(db, self.file_id)?;

        if self.annotation_info.is_none() || !is_annotation_pass_enabled(db) {
            self.disposable = CancellationToken::never();
            return Some(Vec::new());
        }

        if self.disposable.is_cancelled() {
            return None;
        }
        let annotation_result = self
            .annotation_info
            .as_deref()
            .and_then(|info| LazyLock::force(info).as_ref())?;
        let highlights = &mut self.highlights;
        let result = catch_unwind(AssertUnwindSafe(|| {
            highlights.add_highlights_for_file(
                db,
                &file,
                annotation_result,
                Applicability::Unspecified,
            );
        }));
        if let Err(payload) = result {
            if Cancelled::is_cancelled_payload(&*payload) {
                resume_unwind(payload);
            }
            tracing::error!("failed to apply the external linter messages to {file:?}");
        }
        if self.disposable.is_cancelled() {
            return None;
        }
        Some(std::mem::take(&mut self.highlights))
    }
}

fn is_annotation_pass_enabled(db: &RoverDb) -> bool {
    db.service::<RsExternalLinterProjectSettingsService>()
        .run_on_the_fly()
}

/// Creates the external linter passes of files with changes.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsExternalLinterPassFactory;

impl RsExternalLinterPassFactory {
    /// The pass of a changed file. It starts the linter right away: there is no delay merging
    /// consecutive updates, the linter result being shared by the files of a workspace.
    pub fn create_highlighting_pass(
        &self,
        file_id: FileId,
        dirty_range: Option<TextRange>,
    ) -> Option<RsExternalLinterPass> {
        dirty_range.map(|_| RsExternalLinterPass::new(file_id))
    }
}
