//! Ported from intellij-rust: src/test/kotlin/org/rust/MockServerFixture.kt

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::panic::{self, AssertUnwindSafe};
use std::sync::Arc;
use std::thread::JoinHandle;

use parking_lot::Mutex;
use rover_ide::utils::io_utils::USER_AGENT;

use crate::util::panic_message;

/// A request received by a [`MockServerFixture`], okhttp's `RecordedRequest`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordedRequest {
    pub method: String,
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl RecordedRequest {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

/// A response of a [`MockServerFixture`], okhttp's `MockResponse`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MockResponse {
    pub code: u16,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl Default for MockResponse {
    fn default() -> MockResponse {
        MockResponse {
            code: 200,
            headers: Vec::new(),
            body: String::new(),
        }
    }
}

impl MockResponse {
    pub fn with_response_code(mut self, code: u16) -> MockResponse {
        self.code = code;
        self
    }

    pub fn with_body(mut self, body: impl Into<String>) -> MockResponse {
        self.body = body.into();
        self
    }

    pub fn with_header(mut self, name: &str, value: &str) -> MockResponse {
        self.headers.push((name.to_owned(), value.to_owned()));
        self
    }
}

/// `ResponseHandler`: `None` answers 404.
pub type ResponseHandler = Box<dyn FnMut(&RecordedRequest) -> Option<MockResponse> + Send>;

struct State {
    handler: Option<ResponseHandler>,
    /// The failures of the handler or of the checks of the dispatcher, reported by the test.
    failures: Vec<String>,
}

/// An HTTP server on a local port answering requests with a handler, okhttp's `MockWebServer`
/// as `MockServerFixture` sets it up: every request must come with the plugin's user agent.
pub struct MockServerFixture {
    base_url: String,
    state: Arc<Mutex<State>>,
    thread: Option<JoinHandle<()>>,
    listener: TcpListener,
}

impl MockServerFixture {
    #[track_caller]
    pub fn new() -> MockServerFixture {
        let listener = TcpListener::bind("127.0.0.1:0")
            .unwrap_or_else(|error| panic!("cannot start the mock server: {error}"));
        let address = listener
            .local_addr()
            .expect("invariant: a bound listener has an address");
        let state = Arc::new(Mutex::new(State {
            handler: None,
            failures: Vec::new(),
        }));
        let accepting = listener
            .try_clone()
            .expect("invariant: a listener can be cloned");
        let thread_state = state.clone();
        let thread = std::thread::spawn(move || {
            for stream in accepting.incoming() {
                let Ok(stream) = stream else {
                    continue;
                };
                if !serve(stream, &thread_state) {
                    break;
                }
            }
        });
        MockServerFixture {
            base_url: format!("http://{address}/"),
            state,
            thread: Some(thread),
            listener,
        }
    }

    /// `mockWebServer.url("/")`.
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    pub fn with_handler(
        &self,
        handler: impl FnMut(&RecordedRequest) -> Option<MockResponse> + Send + 'static,
    ) {
        self.state.lock().handler = Some(Box::new(handler));
    }

    /// Fails the test with the failures of the handler, which ran on the server thread.
    #[track_caller]
    pub fn check_no_failures(&self) {
        let failures = std::mem::take(&mut self.state.lock().failures);
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }
}

impl Default for MockServerFixture {
    fn default() -> MockServerFixture {
        MockServerFixture::new()
    }
}

impl Drop for MockServerFixture {
    fn drop(&mut self) {
        if let Ok(address) = self.listener.local_addr() {
            // Wakes the accepting thread up, which stops on a connection without a request.
            let _ = TcpStream::connect(address);
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Answers one connection; `false` stops the server.
fn serve(stream: TcpStream, state: &Mutex<State>) -> bool {
    let mut reader = BufReader::new(&stream);
    let Some(request) = read_request(&mut reader) else {
        return false;
    };
    let response = {
        let mut state = state.lock();
        if request.header("User-Agent") != Some(USER_AGENT) {
            state.failures.push(format!(
                "expected the user agent `{USER_AGENT}`, got {:?}",
                request.header("User-Agent")
            ));
        }
        let response = match state.handler.as_mut() {
            Some(handler) => panic::catch_unwind(AssertUnwindSafe(|| handler(&request))),
            None => Ok(None),
        };
        match response {
            Ok(response) => {
                response.unwrap_or_else(|| MockResponse::default().with_response_code(404))
            }
            Err(payload) => {
                state.failures.push(panic_message(payload.as_ref()));
                MockResponse::default().with_response_code(500)
            }
        }
    };
    let mut out = format!("HTTP/1.1 {} Mock\r\n", response.code);
    for (name, value) in &response.headers {
        out.push_str(&format!("{name}: {value}\r\n"));
    }
    out.push_str(&format!(
        "Content-Length: {}\r\nConnection: close\r\n\r\n{}",
        response.body.len(),
        response.body
    ));
    let mut stream = stream;
    let _ = stream.write_all(out.as_bytes());
    true
}

fn read_request(reader: &mut impl BufRead) -> Option<RecordedRequest> {
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    let mut parts = line.split_whitespace();
    let method = parts.next()?.to_owned();
    let path = parts.next()?.to_owned();
    let mut headers = Vec::new();
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).ok()?;
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        let (name, value) = line.split_once(':')?;
        headers.push((name.trim().to_owned(), value.trim().to_owned()));
    }
    let length = headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("Content-Length"))
        .and_then(|(_, value)| value.parse::<usize>().ok())
        .unwrap_or(0);
    let mut body = vec![0; length];
    reader.read_exact(&mut body).ok()?;
    Some(RecordedRequest {
        method,
        path,
        headers,
        body: String::from_utf8_lossy(&body).into_owned(),
    })
}
