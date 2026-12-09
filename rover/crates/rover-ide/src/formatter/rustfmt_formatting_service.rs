//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/formatter/RustfmtFormattingService.kt

use std::sync::Arc;

use rover_base::cancel::CancellationSource;
use rover_base::ids::FileId;
use rover_base::notifications::NotificationSink;
use rover_base::vfs::VfsPath;
use rover_cargo::project::model::CargoProject;
use rover_cargo::project::settings::RustfmtProjectSettingsService;
use rover_cargo::project::workspace::Edition;
use rover_cargo::toolchain::RsToolchainBase;
use rover_cargo::toolchain::tools::{Rustfmt, RustfmtArgs};
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;
use rustc_hash::FxHashSet;

/// A feature supported by a formatting service, IntelliJ's `FormattingService.Feature`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FormattingServiceFeature {
    /// The service can provide fast formatting of multiple collected ranges. It must also support
    /// [`FormattingServiceFeature::FormatFragments`].
    AdHocFormatting,
    /// The service can format multiple text ranges within the same document as opposed to
    /// complete file only.
    FormatFragments,
    OptimizeImports,
}

/// What caused the formatting request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FormattingReason {
    ReformatCode,
    ReformatCodeBeforeCommit,
    Implicit,
}

/// A request to format a document asynchronously, IntelliJ's `AsyncFormattingRequest`.
pub trait AsyncFormattingRequest: Send + Sync {
    fn document_text(&self) -> String;

    /// The file the document belongs to, `None` for in-memory documents.
    fn file(&self) -> Option<FileId>;

    /// Reports the formatted text, `None` if nothing has to change.
    fn on_text_ready(&self, updated_text: Option<&str>);

    fn on_error(&self, title: &str, message: &str);
}

/// A formatting job created by an [`AsyncDocumentFormattingService`].
pub trait FormattingTask: Send + Sync {
    fn run(&self);

    /// Returns `true` if the task has been cancelled.
    fn cancel(&self) -> bool;

    fn is_run_under_progress(&self) -> bool {
        false
    }
}

/// A formatting service producing the formatted text on a background thread, IntelliJ's
/// `AsyncDocumentFormattingService`.
pub trait AsyncDocumentFormattingService {
    fn features(&self) -> FxHashSet<FormattingServiceFeature>;

    fn can_format(&self, db: &RoverDb, file: FileId, reason: FormattingReason) -> bool;

    fn create_formatting_task(
        &self,
        db: &RoverDb,
        request: Arc<dyn AsyncFormattingRequest>,
    ) -> Option<Box<dyn FormattingTask>>;

    fn notification_group_id(&self) -> &'static str;

    fn name(&self) -> &'static str;
}

pub struct RustfmtFormattingService {
    notifications: Arc<dyn NotificationSink>,
}

impl RustfmtFormattingService {
    pub fn new(notifications: Arc<dyn NotificationSink>) -> RustfmtFormattingService {
        RustfmtFormattingService { notifications }
    }
}

impl AsyncDocumentFormattingService for RustfmtFormattingService {
    fn features(&self) -> FxHashSet<FormattingServiceFeature> {
        FxHashSet::default()
    }

    fn can_format(&self, db: &RoverDb, file: FileId, reason: FormattingReason) -> bool {
        RsFile::from_file_id(db, file).is_some()
            && db.service::<RustfmtProjectSettingsService>().use_rustfmt()
            && reason == FormattingReason::ReformatCode
    }

    fn create_formatting_task(
        &self,
        db: &RoverDb,
        request: Arc<dyn AsyncFormattingRequest>,
    ) -> Option<Box<dyn FormattingTask>> {
        todo!()
    }

    fn notification_group_id(&self) -> &'static str {
        "Rust Plugin"
    }

    fn name(&self) -> &'static str {
        "rustfmt"
    }
}

/// Runs rustfmt on the text of the document of `file` and reports the result to `request`.
pub struct RustfmtFormattingTask {
    request: Arc<dyn AsyncFormattingRequest>,
    toolchain: Arc<dyn RsToolchainBase>,
    rustfmt: Rustfmt,
    cargo_project: Arc<CargoProject>,
    file: VfsPath,
    edition: Edition,
    settings: RustfmtArgs,
    notifications: Arc<dyn NotificationSink>,
    cancellation: CancellationSource,
}

impl FormattingTask for RustfmtFormattingTask {
    fn run(&self) {
        todo!()
    }

    fn cancel(&self) -> bool {
        self.cancellation.cancel();
        true
    }

    fn is_run_under_progress(&self) -> bool {
        true
    }
}
