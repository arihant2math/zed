//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/formatter/RustfmtFormattingService.kt

use std::sync::Arc;

use indexmap::IndexMap;
use rover_base::bundle::RsBundle;
use rover_base::cancel::CancellationSource;
use rover_base::ids::FileId;
use rover_base::notifications::NotificationSink;
use rover_base::openapiext::{CommandLineExt, RsProcessResultExt};
use rover_base::vfs::VfsPath;
use rover_cargo::project::model::CargoProject;
use rover_cargo::project::settings::{
    RustProjectSettingsService, RustfmtProjectSettingsService, toolchain,
};
use rover_cargo::project::workspace::Edition;
use rover_cargo::toolchain::RsToolchainBase;
use rover_cargo::toolchain::tools::{Rustfmt, RustfmtArgs, RustfmtExt, RustfmtProject, Rustup};
use rover_core::psi::ext::RsElementPsiElementExt;
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;
use rustc_hash::FxHashSet;

use super::util::RustfmtTestmarks;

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
        let file = request.file()?;
        let path = db.file_path(file)?;
        let cargo_project = db.cargo_projects()?.find_project_for_file(&path)?;
        let toolchain = toolchain(&db.service::<RustProjectSettingsService>())?;
        let rustfmt = toolchain.rustfmt();
        let settings = db.service::<RustfmtProjectSettingsService>();
        let settings = RustfmtArgs {
            additional_arguments: settings.additional_arguments(),
            channel: settings.channel(),
            envs: settings.envs().into_iter().collect::<IndexMap<_, _>>(),
        };
        let edition = RsFile::from_file_id(db, file)
            .and_then(|file| file.edition(db))
            .unwrap_or_default();

        Some(Box::new(RustfmtFormattingTask {
            request,
            toolchain,
            rustfmt,
            cargo_project,
            file: path,
            edition,
            settings,
            notifications: self.notifications.clone(),
            cancellation: CancellationSource::new(),
        }))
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
        RustfmtTestmarks::RUSTFMT_USED.hit();

        if Rustup::check_need_install_rustfmt(
            Some(&self.toolchain),
            self.cargo_project.working_directory(),
            self.notifications.as_ref(),
        ) {
            self.request
                .on_text_ready(Some(&self.request.document_text()));
            return;
        }

        let project = RustfmtProject {
            working_directory: self.cargo_project.working_directory(),
            rustc_version: self
                .cargo_project
                .rustc_info()
                .and_then(|info| info.version.as_ref()),
        };
        let Some(mut command_line) =
            self.rustfmt
                .create_command_line(project, &self.settings, self.edition, &self.file)
        else {
            return;
        };

        let text = self.request.document_text();
        let result = command_line
            .execute(
                &self.cancellation.token(),
                Some(text.as_bytes()),
                None,
                None,
            )
            .ignore_exit_code();
        let title = RsBundle::message("notification.title.rustfmt", &[]);
        match result {
            Ok(output) if output.is_cancelled => {}
            Ok(output) if output.exit_code == 0 => self.request.on_text_ready(Some(&output.stdout)),
            Ok(output) => self.request.on_error(&title, &output.stderr),
            Err(error) => self.request.on_error(&title, &error.to_string()),
        }
    }

    fn cancel(&self) -> bool {
        self.cancellation.cancel();
        true
    }

    fn is_run_under_progress(&self) -> bool {
        true
    }
}
