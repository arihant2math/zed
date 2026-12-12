//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/notifications/RsExternalLinterSlowRunNotifier.kt
//!
//! State the server keeps across requests: the sessions of interactive refactorings, the
//! external linter runs, the suggested refactorings and the consoles.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use lsp_types as lsp;
use parking_lot::Mutex;
use rover_base::ids::FileId;
use rover_ide::framework::FileRange;
use rustc_hash::FxHashMap;

use crate::config::ExternalLinterOptions;
use crate::handlers::console::Consoles;
use crate::protocol::{
    LinterStatus, LinterStatusParams, RefactoringKind, RefactoringPrepareData,
    RefactoringUserInput, SuggestedParameter, SuggestedRefactoringKind,
};
use crate::server::Notifier;

/// What all handlers share, whichever thread they run on.
pub(crate) struct SharedState {
    pub notifier: Notifier,
    pub refactorings: Mutex<RefactoringSessions>,
    pub linter: Mutex<LinterTracker>,
    pub suggested: Mutex<SuggestedRefactorings>,
    pub consoles: Consoles,
    /// The `unused_imports` diagnostics of the last external linter run, by document, for
    /// `source.organizeImports`.
    pub unused_imports: Mutex<FxHashMap<lsp::Url, Vec<lsp::Diagnostic>>>,
    /// The semantic tokens last sent for each document, which `semanticTokens/full/delta`
    /// requests refer to by their result id.
    pub semantic_tokens: Mutex<FxHashMap<lsp::Url, lsp::SemanticTokens>>,
    next_id: AtomicU64,
}

impl SharedState {
    pub fn new(notifier: Notifier) -> SharedState {
        SharedState {
            consoles: Consoles::new(notifier.clone()),
            notifier,
            refactorings: Mutex::new(RefactoringSessions::default()),
            linter: Mutex::new(LinterTracker::new(ExternalLinterOptions::default())),
            suggested: Mutex::new(SuggestedRefactorings::default()),
            unused_imports: Mutex::new(FxHashMap::default()),
            semantic_tokens: Mutex::new(FxHashMap::default()),
            next_id: AtomicU64::new(1),
        }
    }

    /// A fresh id for a session of any kind.
    pub fn next_id(&self) -> String {
        self.next_id.fetch_add(1, Ordering::Relaxed).to_string()
    }
}

/// An interactive refactoring between `rover/refactoring/prepare` and the `apply` that
/// completes it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct RefactoringSession {
    pub kind: RefactoringKind,
    pub selection: FileRange,
    pub files: Vec<FileId>,
    /// The text of the file of the selection when the session started: the session is stale
    /// once it changes.
    pub text: Arc<str>,
    /// The answers of the user to the steps of the refactoring so far.
    pub answers: Vec<RefactoringUserInput>,
    /// The step the user is answering.
    pub step: RefactoringPrepareData,
    /// The refactoring asks nothing: the step only confirms it, and its answer is ignored.
    pub confirm_only: bool,
    last_used: Instant,
}

impl RefactoringSession {
    pub fn new(
        kind: RefactoringKind,
        selection: FileRange,
        files: Vec<FileId>,
        text: Arc<str>,
        step: RefactoringPrepareData,
        confirm_only: bool,
    ) -> RefactoringSession {
        RefactoringSession {
            kind,
            selection,
            files,
            text,
            answers: Vec::new(),
            step,
            confirm_only,
            last_used: Instant::now(),
        }
    }

    /// The answers once `input` answers the current step.
    pub fn answers_with(&self, input: &RefactoringUserInput) -> Vec<RefactoringUserInput> {
        let mut answers = self.answers.clone();
        if !self.confirm_only {
            answers.push(input.clone());
        }
        answers
    }
}

/// The refactoring sessions, short-lived: they expire after a while and the oldest ones are
/// dropped when there are too many.
#[derive(Debug, Default)]
pub(crate) struct RefactoringSessions {
    sessions: FxHashMap<String, RefactoringSession>,
}

impl RefactoringSessions {
    const TIME_TO_LIVE: Duration = Duration::from_secs(30 * 60);
    const MAX_SESSIONS: usize = 16;

    pub fn insert(&mut self, id: String, session: RefactoringSession) {
        let now = Instant::now();
        self.sessions
            .retain(|_, session| now.duration_since(session.last_used) < Self::TIME_TO_LIVE);
        while self.sessions.len() >= Self::MAX_SESSIONS {
            let oldest = self
                .sessions
                .iter()
                .min_by_key(|(_, session)| session.last_used)
                .map(|(id, _)| id.clone());
            match oldest {
                Some(oldest) => self.sessions.remove(&oldest),
                None => break,
            };
        }
        self.sessions.insert(id, session);
    }

    /// The live session `id`, marked as used.
    pub fn get(&mut self, id: &str) -> Option<RefactoringSession> {
        let session = self.sessions.get_mut(id)?;
        if session.last_used.elapsed() >= Self::TIME_TO_LIVE {
            self.sessions.remove(id);
            return None;
        }
        session.last_used = Instant::now();
        Some(session.clone())
    }

    /// Records that the user answered the current step and is shown `step` next.
    pub fn advance(
        &mut self,
        id: &str,
        answers: Vec<RefactoringUserInput>,
        step: RefactoringPrepareData,
    ) {
        if let Some(session) = self.sessions.get_mut(id) {
            session.answers = answers;
            session.step = step;
            session.confirm_only = false;
            session.last_used = Instant::now();
        }
    }

    pub fn remove(&mut self, id: &str) -> Option<RefactoringSession> {
        self.sessions.remove(id)
    }
}

/// The state of the external linter: whether it is running, how long its last runs took and
/// whether they were slow enough to warn about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LinterTracker {
    pub options: ExternalLinterOptions,
    pub in_progress: bool,
    last_duration_ms: Option<u64>,
    durations: VecDeque<u64>,
}

impl LinterTracker {
    /// The number of runs that must all be slow for a warning.
    pub const SLOW_RUNS: usize = 5;

    pub fn new(options: ExternalLinterOptions) -> LinterTracker {
        LinterTracker {
            options,
            in_progress: false,
            last_duration_ms: None,
            durations: VecDeque::with_capacity(Self::SLOW_RUNS),
        }
    }

    pub fn report_duration(&mut self, duration_ms: u64) {
        self.last_duration_ms = Some(duration_ms);
        self.durations.push_back(duration_ms);
        while self.durations.len() > Self::SLOW_RUNS {
            self.durations.pop_front();
        }
    }

    /// Whether all of the last runs were slower than the configured maximum.
    pub fn is_slow(&self) -> bool {
        let min_duration = self.durations.iter().min().copied().unwrap_or(0);
        self.durations.len() == Self::SLOW_RUNS && min_duration > self.options.max_duration_ms
    }

    pub fn status(&self) -> LinterStatus {
        LinterStatus {
            tool: self.options.tool,
            run_on_the_fly: self.options.run_on_the_fly,
            in_progress: self.in_progress,
            last_duration_ms: self.last_duration_ms,
        }
    }

    pub fn params(&self) -> LinterStatusParams {
        LinterStatusParams {
            status: self.status(),
            slow_run_warning: self.is_slow(),
        }
    }
}

/// A refactoring the engine suggests after the user edited a declaration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuggestedRefactoring {
    pub kind: SuggestedRefactoringKind,
    /// The range of the declaration the refactoring is suggested for.
    pub range: FileRange,
    pub label: String,
    pub old_signature: String,
    pub new_signature: String,
    pub new_parameters: Vec<SuggestedParameter>,
}

/// The suggested refactorings by id, at most one per file.
#[derive(Debug, Default)]
pub(crate) struct SuggestedRefactorings {
    by_id: FxHashMap<String, SuggestedRefactoring>,
}

impl SuggestedRefactorings {
    /// Replaces the suggestion of the file of `refactoring`.
    pub fn suggest(&mut self, id: String, refactoring: SuggestedRefactoring) {
        let file_id = refactoring.range.file_id;
        self.by_id.retain(|_, it| it.range.file_id != file_id);
        self.by_id.insert(id, refactoring);
    }

    /// Drops the suggestion of `file_id`, returning whether there was one.
    pub fn clear(&mut self, file_id: FileId) -> bool {
        let before = self.by_id.len();
        self.by_id.retain(|_, it| it.range.file_id != file_id);
        self.by_id.len() != before
    }

    pub fn get(&self, id: &str) -> Option<SuggestedRefactoring> {
        self.by_id.get(id).cloned()
    }

    pub fn remove(&mut self, id: &str) -> Option<SuggestedRefactoring> {
        self.by_id.remove(id)
    }
}
