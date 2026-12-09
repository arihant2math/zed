//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/actions/ShareInPlaygroundAction.kt

use std::cell::RefCell;

use rover_base::notifications::NotificationSink;
use rover_base::openapiext::is_unit_test_mode;
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;
use serde::{Deserialize, Serialize};

use crate::framework::editor::Editor;

/// Shares the selected code, or the whole file, on the Rust Playground
/// (<https://play.rust-lang.org>) as a GitHub gist.
#[derive(Debug, Clone, Copy, Default)]
pub struct ShareInPlaygroundAction;

/// The confirmation dialog of [`ShareInPlaygroundAction`], IntelliJ's OK/Cancel message dialog
/// with a "Do not ask again" option.
pub trait ShareInPlaygroundUi {
    /// Asks the user whether to share the code. Implementations offering "Do not ask again"
    /// remember an OK answer under [`ShareInPlaygroundAction::SHOW_SHARE_IN_PLAYGROUND_CONFIRMATION`]
    /// and return `true` without asking afterwards.
    fn confirm_share(&mut self, title: &str, message: &str) -> bool;
}

/// What to share: the text of `file` or the selected part of it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Context {
    pub file: RsFile,
    pub text: String,
    pub has_selection: bool,
}

/// The body of the request creating a gist.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PlaygroundCode {
    pub code: String,
}

impl ShareInPlaygroundAction {
    /// The key under which the choice not to ask for confirmation again is stored.
    pub const SHOW_SHARE_IN_PLAYGROUND_CONFIRMATION: &str =
        "rs.show.share.in.playground.confirmation";

    /// The id of the "Copy URL" action of the notification reporting a shared gist.
    pub const COPY_URL_NOTIFICATION_ACTION: &str = "rover.shareInPlayground.copyUrl";

    /// Whether the action is enabled: the file of `editor` is a Rust file.
    pub fn update(&self, db: &RoverDb, editor: &Editor) -> bool {
        RsFile::from_file_id(db, editor.file_id()).is_some()
    }

    /// Shares the selected text of `editor`, or the whole file if nothing is selected. Returns
    /// the playground URL of the shared code.
    pub fn action_performed(
        &self,
        db: &RoverDb,
        editor: &Editor,
        ui: &mut dyn ShareInPlaygroundUi,
        notifications: &dyn NotificationSink,
    ) -> Option<String> {
        todo!()
    }

    /// Asks `ui` for confirmation, uploads the code of `context` as a gist and reports the
    /// playground URL, or the failure, to `notifications`. Returns the playground URL of the
    /// shared code.
    pub fn perform_action(
        db: &RoverDb,
        context: &Context,
        ui: &mut dyn ShareInPlaygroundUi,
        notifications: &dyn NotificationSink,
    ) -> Option<String> {
        todo!()
    }

    /// The release channel of the toolchain of the Cargo project of `file`, `stable` if it is
    /// unknown.
    pub fn channel(db: &RoverDb, file: &RsFile) -> String {
        todo!()
    }

    /// The edition of the crate of `file`, as written in `Cargo.toml`.
    pub fn edition(db: &RoverDb, file: &RsFile) -> &'static str {
        todo!()
    }

    pub fn playground_url(channel: &str, edition: &str, gist_id: &str) -> String {
        format!("https://play.rust-lang.org/?version={channel}&edition={edition}&gist={gist_id}")
    }
}

/// Uploads `text` as a gist through the playground and returns the id of the gist.
fn create_gist(text: &str) -> anyhow::Result<String> {
    todo!()
}

fn confirm_share(
    db: &RoverDb,
    file: &RsFile,
    has_selection: bool,
    ui: &mut dyn ShareInPlaygroundUi,
) -> bool {
    todo!()
}

thread_local! {
    static MOCK: RefCell<Option<String>> = const { RefCell::new(None) };
}

fn playground_host() -> String {
    if is_unit_test_mode() {
        MOCK.with_borrow(Clone::clone)
            .expect("Use `with_mock_playground_host`")
    } else {
        "https://play.rust-lang.org".to_owned()
    }
}

/// Runs `action` with requests to the playground sent to `host` instead.
pub fn with_mock_playground_host(host: &str, action: impl FnOnce()) {
    struct ResetMock;

    impl Drop for ResetMock {
        fn drop(&mut self) {
            MOCK.set(None);
        }
    }

    MOCK.set(Some(host.to_owned()));
    let _reset = ResetMock;
    action();
}
