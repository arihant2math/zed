//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/completion/CratesIoApi.kt

use std::cell::RefCell;
use std::io::Read;
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use rover_base::bundle::RsBundle;
use rover_base::cancel::{check_canceled_current, current_cancellation_token};
use rover_base::notifications::{
    LoggingNotificationSink, Notification, NotificationSeverity, NotificationSink,
};
use rover_base::openapiext::is_unit_test_mode;
use rover_db::RoverDb;
use rover_ide::framework::completion::DUMMY_IDENTIFIER_TRIMMED;
use rover_ide::utils::io_utils::USER_AGENT;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::toml_syntax::TomlKeySegment;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SearchResult {
    pub crates: Vec<CrateDescription>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) struct CrateInfoResult {
    #[serde(rename = "crate")]
    pub crate_: CrateDescription,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CrateDescription {
    pub name: String,
    pub max_version: String,
}

impl CrateDescription {
    pub fn dependency_line(&self) -> String {
        format!("{} = \"{}\"", self.name, self.max_version)
    }
}

const CONNECTION_TIMEOUT: Duration = Duration::from_secs(10);
const READ_TIMEOUT: Duration = Duration::from_secs(60);
const POLL_INTERVAL: Duration = Duration::from_millis(10);

/// Searches crates.io for crates matching the text of `key`.
pub fn search_crate(db: &RoverDb, key: &TomlKeySegment) -> Vec<CrateDescription> {
    if is_unit_test_mode() {
        return mocked_crates();
    }

    let name = original_text(key);
    if name.is_empty() {
        return Vec::new();
    }

    let path = format!("crates?page=1&per_page=100&q={}", percent_encode(&name));
    request_crates_io::<SearchResult>(db, &path).map_or_else(Vec::new, |response| response.crates)
}

/// The latest version of the crate named by `key` on crates.io.
pub fn get_crate_last_version(db: &RoverDb, key: &TomlKeySegment) -> Option<String> {
    if is_unit_test_mode() {
        return mocked_crates().into_iter().next().map(|it| it.max_version);
    }

    let name = original_text(key);
    if name.is_empty() {
        return None;
    }

    let response =
        request_crates_io::<CrateInfoResult>(db, &format!("crates/{}", percent_encode(&name)))?;
    Some(response.crate_.max_version)
}

fn mocked_crates() -> Vec<CrateDescription> {
    MOCK.with_borrow(Clone::clone)
        .expect("invariant: crates.io searches are mocked in unit tests")
}

/// The text of the key in the file completion was invoked in: the text of its copy without the
/// dummy identifier completion inserts.
fn original_text(key: &TomlKeySegment) -> String {
    key.syntax().text().replace(DUMMY_IDENTIFIER_TRIMMED, "")
}

fn percent_encode(text: &str) -> String {
    let mut encoded = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                encoded.push(char::from(byte))
            }
            _ => encoded.push_str(&format!("%{byte:02X}")),
        }
    }
    encoded
}

/// Requests `https://crates.io/api/v1/{path}`, notifying the user if the request or the
/// parsing of the response fails.
fn request_crates_io<T: DeserializeOwned>(db: &RoverDb, path: &str) -> Option<T> {
    let response = match read_url(&format!("https://crates.io/api/v1/{path}")) {
        Ok(response) => response,
        Err(error) => {
            tracing::debug!("crates.io request failed: {error}");
            notify_warning(db, "notification.content.could.not.reach.crates.io");
            return None;
        }
    };
    match serde_json::from_str(&response) {
        Ok(result) => Some(result),
        Err(error) => {
            tracing::debug!("bad answer from crates.io: {error}");
            notify_warning(db, "notification.content.bad.answer.from.crates.io");
            None
        }
    }
}

fn notify_warning(db: &RoverDb, message_key: &str) {
    let notification = Notification::new(
        "",
        RsBundle::message(message_key, &[]),
        NotificationSeverity::Warning,
    );
    match db.try_service::<dyn NotificationSink>() {
        Some(sink) => sink.notify(notification),
        None => LoggingNotificationSink.notify(notification),
    }
}

/// Reads the body of `url` using the `curl` executable, as the engine has no TLS client.
/// Unwinds with `Cancelled` and stops the transfer if the active cancellation token is
/// cancelled meanwhile.
fn read_url(url: &str) -> std::io::Result<String> {
    check_canceled_current();
    let mut child = Command::new("curl")
        .args(["--silent", "--show-error", "--fail", "--location"])
        .args(["--user-agent", USER_AGENT])
        .args([
            "--connect-timeout",
            &CONNECTION_TIMEOUT.as_secs().to_string(),
        ])
        .args(["--max-time", &READ_TIMEOUT.as_secs().to_string()])
        .args(["--url", url])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut stdout = child.stdout.take().expect("invariant: stdout is piped");
    let mut stderr = child.stderr.take().expect("invariant: stderr is piped");
    let stdout_reader = thread::spawn(move || {
        let mut body = Vec::new();
        stdout.read_to_end(&mut body).map(|_| body)
    });
    let stderr_reader = thread::spawn(move || {
        let mut message = Vec::new();
        stderr.read_to_end(&mut message).map(|_| message)
    });

    let token = current_cancellation_token();
    let status = loop {
        if token.is_cancelled() {
            let _ = child.kill();
            let _ = child.wait();
            check_canceled_current();
        }
        if let Some(status) = child.try_wait()? {
            break status;
        }
        thread::sleep(POLL_INTERVAL);
    };
    let body = stdout_reader
        .join()
        .map_err(|_| std::io::Error::other("reader thread panicked"))??;
    let message = stderr_reader
        .join()
        .map_err(|_| std::io::Error::other("reader thread panicked"))??;
    if !status.success() {
        return Err(std::io::Error::other(
            String::from_utf8_lossy(&message).trim().to_owned(),
        ));
    }
    String::from_utf8(body).map_err(std::io::Error::other)
}

thread_local! {
    static MOCK: RefCell<Option<Vec<CrateDescription>>> = const { RefCell::new(None) };
}

/// Runs `action` with crates.io searches answered by `mock`.
pub fn with_mocked_crate_search(mock: Vec<CrateDescription>, action: impl FnOnce()) {
    struct ResetMock;

    impl Drop for ResetMock {
        fn drop(&mut self) {
            MOCK.with_borrow_mut(|it| *it = None);
        }
    }

    MOCK.with_borrow_mut(|it| *it = Some(mock));
    let _reset = ResetMock;
    action();
}
