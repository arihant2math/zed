//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/annotator/RsExternalLinterPass.kt

use std::sync::LazyLock;

use rover_base::cancel::CancellationToken;
use rover_base::ids::FileId;
use rover_base::text::TextRange;
use rover_db::RoverDb;

use crate::annotator::rs_external_linter_utils::{
    RsExternalLinterLazyResult, RsExternalLinterResult,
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
        todo!()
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
        todo!()
    }
}

/// Creates the external linter passes of files with changes.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsExternalLinterPassFactory;

impl RsExternalLinterPassFactory {
    /// The delay in milliseconds merging consecutive linter updates of a file.
    pub const TIME_SPAN: u64 = 300;

    pub fn create_highlighting_pass(
        &self,
        file_id: FileId,
        dirty_range: Option<TextRange>,
    ) -> Option<RsExternalLinterPass> {
        dirty_range.map(|_| RsExternalLinterPass::new(file_id))
    }
}
