//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/actions/ShareInPlaygroundAction.kt

use std::cell::RefCell;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::process::{Command, Stdio};
use std::time::Duration;

use anyhow::{Context as _, anyhow, bail};
use rover_base::bundle::RsBundle;
use rover_base::notifications::{Notification, NotificationSeverity, NotificationSink};
use rover_base::openapiext::{JsonUtils, is_unit_test_mode};
use rover_core::psi::ext::RsElementExt;
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::framework::editor::Editor;
use crate::utils::io_utils::USER_AGENT;

const CONNECTION_TIMEOUT: Duration = Duration::from_millis(10_000);
const READ_TIMEOUT: Duration = Duration::from_millis(60_000);
const MAX_REDIRECTS: usize = 20;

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
        let file = RsFile::from_file_id(db, editor.file_id())?;
        let (text, has_selection) = match editor.selected_text() {
            Some(selected_text) => (selected_text.to_owned(), true),
            None => (file.psi_node().text(db), false),
        };
        let context = Context {
            file,
            text,
            has_selection,
        };
        Self::perform_action(db, &context, ui, notifications)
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
        let Context {
            file,
            text,
            has_selection,
        } = context;
        if !confirm_share(db, file, *has_selection, ui) {
            return None;
        }

        let channel = Self::channel(db, file);
        let edition = Self::edition(db, file);

        let title = RsBundle::message("action.Rust.ShareInPlayground.notification.title", &[]);
        match create_gist(text) {
            Ok(gist_id) => {
                let url = Self::playground_url(&channel, edition, &gist_id);
                notifications.notify(
                    Notification::new(
                        title,
                        RsBundle::message(
                            "action.Rust.ShareInPlayground.notification.text",
                            &[&url],
                        ),
                        NotificationSeverity::Information,
                    )
                    .with_action(
                        Self::COPY_URL_NOTIFICATION_ACTION,
                        RsBundle::message(
                            "action.Rust.ShareInPlayground.notification.copy.url.text",
                            &[],
                        ),
                    ),
                );
                Some(url)
            }
            Err(error) => {
                if !is_unit_test_mode() {
                    tracing::error!("failed to share the code in the Rust Playground: {error:#}");
                }
                notifications.notify(Notification::new(
                    title,
                    RsBundle::message("action.Rust.ShareInPlayground.notification.error", &[]),
                    NotificationSeverity::Error,
                ));
                None
            }
        }
    }

    /// The release channel of the toolchain of the Cargo project of `file`, `stable` if it is
    /// unknown.
    pub fn channel(db: &RoverDb, file: &RsFile) -> String {
        file.cargo_project(db)
            .and_then(|project| project.rustc_info()?.version.as_ref()?.channel.channel())
            .unwrap_or("stable")
            .to_owned()
    }

    /// The edition of the crate of `file`, as written in `Cargo.toml`.
    pub fn edition(db: &RoverDb, file: &RsFile) -> &'static str {
        file.containing_crate(db).edition().presentation()
    }

    pub fn playground_url(channel: &str, edition: &str, gist_id: &str) -> String {
        format!("https://play.rust-lang.org/?version={channel}&edition={edition}&gist={gist_id}")
    }
}

/// Uploads `text` as a gist through the playground and returns the id of the gist.
fn create_gist(text: &str) -> anyhow::Result<String> {
    let body = serde_json::to_string(&PlaygroundCode {
        code: text.to_owned(),
    })?;
    let url = format!("{}/meta/gist/", playground_host());
    let response = post_json(&url, &body)?;

    let json = JsonUtils::parse_json_object(Some(&response), true)?;
    match json.get("id") {
        Some(Value::String(id)) => Ok(id.clone()),
        Some(Value::Number(id)) => Ok(id.to_string()),
        Some(Value::Bool(id)) => Ok(id.to_string()),
        _ => bail!("the response has no `id`: {response}"),
    }
}

/// Posts `body` to `url`, following redirects, and returns the body of the response.
fn post_json(url: &str, body: &str) -> anyhow::Result<String> {
    let mut url = url.to_owned();
    let mut method = Method::Post;
    for _ in 0..=MAX_REDIRECTS {
        let response = if let Some(rest) = url.strip_prefix("http://") {
            http_request(rest, method, body)?
        } else if url.starts_with("https://") {
            curl_request(&url, method, body)?
        } else {
            bail!("unsupported URL: {url}");
        };
        match response.status {
            301..=303 | 307 | 308 => {
                let location = response
                    .location
                    .ok_or_else(|| anyhow!("redirect without `Location`"))?;
                url = resolve_location(&url, &location);
                if response.status == 303 || (matches!(response.status, 301 | 302)) {
                    method = Method::Get;
                }
            }
            200..=299 => return Ok(response.body),
            status => bail!("unexpected response status {status}"),
        }
    }
    bail!("too many redirects")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Method {
    Get,
    Post,
}

impl Method {
    fn name(self) -> &'static str {
        match self {
            Method::Get => "GET",
            Method::Post => "POST",
        }
    }
}

struct Response {
    status: u16,
    location: Option<String>,
    body: String,
}

fn resolve_location(base: &str, location: &str) -> String {
    if location.contains("://") {
        return location.to_owned();
    }
    let (scheme, rest) = base.split_once("://").unwrap_or(("http", base));
    let authority_end = rest.find('/').unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if location.starts_with('/') {
        return format!("{scheme}://{authority}{location}");
    }
    let path = &rest[authority_end..];
    let dir = &path[..path.rfind('/').map_or(0, |index| index + 1)];
    format!(
        "{scheme}://{authority}{}{location}",
        if dir.is_empty() { "/" } else { dir }
    )
}

/// Sends a plain-text HTTP/1.1 request to `rest`, a URL without the scheme.
fn http_request(rest: &str, method: Method, body: &str) -> anyhow::Result<Response> {
    let (authority, path) = match rest.find('/') {
        Some(index) => rest.split_at(index),
        None => (rest, "/"),
    };
    let address = if authority.contains(':') && !authority.ends_with(']') {
        authority.to_owned()
    } else {
        format!("{authority}:80")
    };
    let socket_address = address
        .to_socket_addrs()
        .with_context(|| format!("cannot resolve {address}"))?
        .next()
        .ok_or_else(|| anyhow!("cannot resolve {address}"))?;
    let mut stream = TcpStream::connect_timeout(&socket_address, CONNECTION_TIMEOUT)?;
    stream.set_read_timeout(Some(READ_TIMEOUT))?;
    stream.set_write_timeout(Some(READ_TIMEOUT))?;

    let mut request = format!(
        "{} {path} HTTP/1.1\r\nHost: {authority}\r\nUser-Agent: {USER_AGENT}\r\nAccept: */*\r\nConnection: close\r\n",
        method.name()
    );
    match method {
        Method::Post => request.push_str(&format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )),
        Method::Get => request.push_str("\r\n"),
    }
    stream.write_all(request.as_bytes())?;

    let mut raw = Vec::new();
    stream.read_to_end(&mut raw)?;
    parse_response(&raw)
}

fn parse_response(raw: &[u8]) -> anyhow::Result<Response> {
    let head_end = raw
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .ok_or_else(|| anyhow!("malformed HTTP response"))?;
    let head = String::from_utf8_lossy(&raw[..head_end]);
    let mut lines = head.split("\r\n");
    let status = lines
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|status| status.parse::<u16>().ok())
        .ok_or_else(|| anyhow!("malformed HTTP status line"))?;

    let mut location = None;
    let mut chunked = false;
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        if name.eq_ignore_ascii_case("location") {
            location = Some(value.to_owned());
        } else if name.eq_ignore_ascii_case("transfer-encoding")
            && value.to_ascii_lowercase().contains("chunked")
        {
            chunked = true;
        }
    }

    let payload = &raw[head_end + 4..];
    let body = if chunked {
        decode_chunked(payload)?
    } else {
        payload.to_vec()
    };
    Ok(Response {
        status,
        location,
        body: String::from_utf8(body)?,
    })
}

fn decode_chunked(mut payload: &[u8]) -> anyhow::Result<Vec<u8>> {
    let mut body = Vec::new();
    loop {
        let line_end = payload
            .windows(2)
            .position(|window| window == b"\r\n")
            .ok_or_else(|| anyhow!("malformed chunked body"))?;
        let size = std::str::from_utf8(&payload[..line_end])?;
        let size = size.split(';').next().unwrap_or_default().trim();
        let size = usize::from_str_radix(size, 16)?;
        payload = &payload[line_end + 2..];
        if size == 0 {
            return Ok(body);
        }
        if payload.len() < size {
            bail!("truncated chunked body");
        }
        body.extend_from_slice(&payload[..size]);
        payload = payload.get(size + 2..).unwrap_or_default();
    }
}

/// Sends a request over TLS using the `curl` executable, as the engine has no TLS client.
fn curl_request(url: &str, method: Method, body: &str) -> anyhow::Result<Response> {
    let mut command = Command::new("curl");
    command
        .args([
            "--silent",
            "--show-error",
            "--include",
            "--user-agent",
            USER_AGENT,
        ])
        .args([
            "--connect-timeout",
            &CONNECTION_TIMEOUT.as_secs().to_string(),
        ])
        .args(["--max-time", &READ_TIMEOUT.as_secs().to_string()])
        .args(["--request", method.name()]);
    if method == Method::Post {
        command
            .args(["--header", "Content-Type: application/json"])
            .args(["--data-binary", "@-"]);
    }
    let mut child = command
        .arg(url)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("cannot run `curl`")?;
    let mut stdin = child.stdin.take().expect("stdin is piped");
    let body = body.as_bytes().to_vec();
    let writer = std::thread::spawn(move || {
        if method == Method::Post {
            let _ = stdin.write_all(&body);
        }
    });
    let output = child.wait_with_output()?;
    let _ = writer.join();
    if !output.status.success() {
        bail!(
            "curl failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    parse_response(&output.stdout)
}

fn confirm_share(
    db: &RoverDb,
    file: &RsFile,
    has_selection: bool,
    ui: &mut dyn ShareInPlaygroundUi,
) -> bool {
    let message = if has_selection {
        RsBundle::message(
            "action.Rust.ShareInPlayground.confirmation.selected.text",
            &[],
        )
    } else {
        let name = file.name(db).unwrap_or_default();
        RsBundle::message("action.Rust.ShareInPlayground.confirmation", &[&name])
    };
    let title = RsBundle::message("action.Rust.ShareInPlayground.text", &[]);
    ui.confirm_share(&title, &message)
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
