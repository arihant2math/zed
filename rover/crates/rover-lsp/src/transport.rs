//! JSON-RPC 2.0 messages framed with `Content-Length` headers, exchanged over stdio or over an
//! in-memory channel pair.

use std::fmt;
use std::io::{self, BufRead, Write};
use std::thread;

use crossbeam_channel::{Receiver, Sender, unbounded};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(untagged)]
pub enum RequestId {
    Number(i64),
    String(String),
}

impl fmt::Display for RequestId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RequestId::Number(id) => write!(f, "{id}"),
            RequestId::String(id) => write!(f, "{id:?}"),
        }
    }
}

impl From<i64> for RequestId {
    fn from(id: i64) -> RequestId {
        RequestId::Number(id)
    }
}

impl From<String> for RequestId {
    fn from(id: String) -> RequestId {
        RequestId::String(id)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Request {
    pub id: RequestId,
    pub method: String,
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub params: Value,
}

impl Request {
    pub fn new(id: RequestId, method: impl Into<String>, params: impl Serialize) -> Request {
        Request {
            id,
            method: method.into(),
            params: to_value(params),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Notification {
    pub method: String,
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub params: Value,
}

impl Notification {
    pub fn new(method: impl Into<String>, params: impl Serialize) -> Notification {
        Notification {
            method: method.into(),
            params: to_value(params),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Response {
    pub id: RequestId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<ResponseError>,
}

impl Response {
    pub fn ok(id: RequestId, result: impl Serialize) -> Response {
        Response {
            id,
            result: Some(to_value(result)),
            error: None,
        }
    }

    pub fn err(id: RequestId, code: i32, message: impl Into<String>) -> Response {
        Response {
            id,
            result: None,
            error: Some(ResponseError {
                code,
                message: message.into(),
                data: None,
            }),
        }
    }

    /// The result of a successful response; a missing result stands for `null`.
    pub fn into_result(self) -> Result<Value, ResponseError> {
        match self.error {
            Some(error) => Err(error),
            None => Ok(self.result.unwrap_or(Value::Null)),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResponseError {
    pub code: i32,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

/// JSON-RPC and LSP error codes.
pub mod error_code {
    pub const PARSE_ERROR: i32 = -32700;
    pub const INVALID_REQUEST: i32 = -32600;
    pub const METHOD_NOT_FOUND: i32 = -32601;
    pub const INVALID_PARAMS: i32 = -32602;
    pub const INTERNAL_ERROR: i32 = -32603;
    pub const SERVER_NOT_INITIALIZED: i32 = -32002;
    pub const REQUEST_FAILED: i32 = -32803;
    pub const CONTENT_MODIFIED: i32 = -32801;
    pub const REQUEST_CANCELLED: i32 = -32800;
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Message {
    Request(Request),
    Notification(Notification),
    Response(Response),
}

impl From<Request> for Message {
    fn from(request: Request) -> Message {
        Message::Request(request)
    }
}

impl From<Notification> for Message {
    fn from(notification: Notification) -> Message {
        Message::Notification(notification)
    }
}

impl From<Response> for Message {
    fn from(response: Response) -> Message {
        Message::Response(response)
    }
}

#[derive(Serialize)]
struct JsonRpc<'a> {
    jsonrpc: &'static str,
    #[serde(flatten)]
    message: &'a Message,
}

fn to_value(value: impl Serialize) -> Value {
    serde_json::to_value(value).expect("LSP messages serialize to JSON")
}

fn invalid_data(error: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error)
}

impl Message {
    /// Reads one message, returning `None` at the end of the input.
    pub fn read(reader: &mut impl BufRead) -> io::Result<Option<Message>> {
        let Some(body) = read_frame(reader)? else {
            return Ok(None);
        };
        serde_json::from_str(&body).map(Some).map_err(invalid_data)
    }

    pub fn write(&self, writer: &mut impl Write) -> io::Result<()> {
        let body = serde_json::to_string(&JsonRpc {
            jsonrpc: "2.0",
            message: self,
        })?;
        write!(writer, "Content-Length: {}\r\n\r\n{body}", body.len())?;
        writer.flush()
    }

    fn is_exit(&self) -> bool {
        matches!(self, Message::Notification(notification) if notification.method == "exit")
    }
}

fn read_frame(reader: &mut impl BufRead) -> io::Result<Option<String>> {
    let mut content_length = None;
    let mut line = String::new();
    let mut first = true;
    loop {
        line.clear();
        if reader.read_line(&mut line)? == 0 {
            return if first {
                Ok(None)
            } else {
                Err(io::ErrorKind::UnexpectedEof.into())
            };
        }
        first = false;
        let header = line.trim_end_matches(['\r', '\n']);
        if header.is_empty() {
            break;
        }
        let (name, value) = header
            .split_once(':')
            .ok_or_else(|| invalid_data(format!("malformed header: {header:?}")))?;
        if name.trim().eq_ignore_ascii_case("Content-Length") {
            let length = value.trim().parse::<usize>().map_err(invalid_data)?;
            content_length = Some(length);
        }
    }
    let length = content_length.ok_or_else(|| invalid_data("missing Content-Length header"))?;
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    String::from_utf8(body).map(Some).map_err(invalid_data)
}

/// The two ends of a message stream.
pub struct Connection {
    pub sender: Sender<Message>,
    pub receiver: Receiver<Message>,
}

impl Connection {
    /// A connection over stdin and stdout, served by a reader and a writer thread. The reader
    /// stops after the `exit` notification, the writer once every sender is dropped.
    pub fn stdio() -> (Connection, IoThreads) {
        let (writer_sender, writer_receiver) = unbounded::<Message>();
        let writer = thread::Builder::new()
            .name("rover-lsp-writer".to_owned())
            .spawn(move || {
                let stdout = io::stdout();
                let mut stdout = stdout.lock();
                writer_receiver
                    .into_iter()
                    .try_for_each(|message| message.write(&mut stdout))
            })
            .expect("failed to spawn the writer thread");

        let (reader_sender, reader_receiver) = unbounded::<Message>();
        let reader = thread::Builder::new()
            .name("rover-lsp-reader".to_owned())
            .spawn(move || {
                let stdin = io::stdin();
                let mut stdin = stdin.lock();
                while let Some(message) = Message::read(&mut stdin)? {
                    let is_exit = message.is_exit();
                    if reader_sender.send(message).is_err() || is_exit {
                        break;
                    }
                }
                Ok(())
            })
            .expect("failed to spawn the reader thread");

        let connection = Connection {
            sender: writer_sender,
            receiver: reader_receiver,
        };
        (connection, IoThreads { reader, writer })
    }

    /// Two connected in-memory ends, for the server and a client.
    pub fn memory() -> (Connection, Connection) {
        let (server_sender, client_receiver) = unbounded();
        let (client_sender, server_receiver) = unbounded();
        (
            Connection {
                sender: server_sender,
                receiver: server_receiver,
            },
            Connection {
                sender: client_sender,
                receiver: client_receiver,
            },
        )
    }
}

pub struct IoThreads {
    reader: thread::JoinHandle<io::Result<()>>,
    writer: thread::JoinHandle<io::Result<()>>,
}

impl IoThreads {
    pub fn join(self) -> io::Result<()> {
        let reader = self
            .reader
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic));
        let writer = self
            .writer
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic));
        reader.and(writer)
    }
}
