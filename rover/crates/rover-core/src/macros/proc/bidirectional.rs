//! The bidirectional protocol of `rust-analyzer-proc-macro-srv --format
//! bidirectional-postcard-prototype`: postcard-encoded messages in COBS frames terminated by a
//! zero byte. While expanding a macro, the server asks the client about spans (the file of a
//! span, its line and column, its source text), which is how `Span::local_file()`,
//! `Span::line()` and `Span::column()` work in procedural macros.

use std::io::{self, BufRead, Write};
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::request::{ExpnGlobals, Request, ServerConfig, SpanMode};
use super::response::{ExpandMacroExtended, PanicMessage, Response};
use crate::macros::expansion_dependencies::ProcMacroCallSite;
use crate::macros::range_map::{RangeMap, StickTo};
use crate::macros::tt::FlatTree;

/// The command line argument selecting the protocol.
pub const BIDIRECTIONAL_FORMAT_ARGS: [&str; 2] = ["--format", "bidirectional-postcard-prototype"];

/// A question of the server about a span. Spans are given by their anchor (`file_id` and
/// `ast_id`) and their range relative to the anchor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SubRequest {
    FilePath {
        file_id: u32,
    },
    SourceText {
        file_id: u32,
        ast_id: u32,
        start: u32,
        end: u32,
    },
    LocalFilePath {
        file_id: u32,
    },
    LineColumn {
        file_id: u32,
        ast_id: u32,
        offset: u32,
    },
    ByteRange {
        file_id: u32,
        ast_id: u32,
        start: u32,
        end: u32,
    },
    SpanSource {
        file_id: u32,
        ast_id: u32,
        start: u32,
        end: u32,
        ctx: u32,
    },
    SpanParent {
        file_id: u32,
        ast_id: u32,
        start: u32,
        end: u32,
        ctx: u32,
    },
    SpanJoin {
        file_id: u32,
        first: JoinedSpan,
        second: JoinedSpan,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JoinedSpan {
    pub ast_id: u32,
    pub start: u32,
    pub end: u32,
    pub ctx: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SubResponse {
    FilePath {
        name: String,
    },
    SourceText {
        text: Option<String>,
    },
    LocalFilePath {
        name: Option<String>,
    },
    /// 1-based.
    LineColumn {
        line: u32,
        column: u32,
    },
    ByteRange {
        range: Range<usize>,
    },
    SpanSource {
        file_id: u32,
        ast_id: u32,
        start: u32,
        end: u32,
        ctx: u32,
    },
    SpanParent {
        parent: Option<(u32, u32, u32, u32, u32)>,
    },
    SpanJoin {
        span: Option<JoinedSpan>,
    },
}

/// Answers the questions of the server about the spans of a request.
pub trait SpanQueries: Send + Sync {
    fn answer(&self, request: &SubRequest) -> SubResponse;
}

/// Answers questions about spans that carry no location: the spans of requests in the token
/// id span mode or of macro calls with an unknown location.
pub struct NoSpanLocations;

impl SpanQueries for NoSpanLocations {
    fn answer(&self, request: &SubRequest) -> SubResponse {
        answer_without_location(request)
    }
}

fn answer_without_location(request: &SubRequest) -> SubResponse {
    match *request {
        SubRequest::FilePath { .. } => SubResponse::FilePath {
            name: String::new(),
        },
        SubRequest::SourceText { .. } => SubResponse::SourceText { text: None },
        SubRequest::LocalFilePath { .. } => SubResponse::LocalFilePath { name: None },
        SubRequest::LineColumn { .. } => SubResponse::LineColumn { line: 1, column: 1 },
        SubRequest::ByteRange { start, end, .. } => SubResponse::ByteRange {
            range: start as usize..end as usize,
        },
        SubRequest::SpanSource {
            file_id,
            ast_id,
            start,
            end,
            ctx,
        } => SubResponse::SpanSource {
            file_id,
            ast_id,
            start,
            end,
            ctx,
        },
        SubRequest::SpanParent { .. } => SubResponse::SpanParent { parent: None },
        SubRequest::SpanJoin { first, second, .. } => SubResponse::SpanJoin {
            span: (first.ast_id == second.ast_id).then_some(JoinedSpan {
                ast_id: first.ast_id,
                start: first.start.min(second.start),
                end: first.end.max(second.end),
                ctx: first.ctx,
            }),
        },
    }
}

/// Answers questions about the spans of a request whose input spans are offsets in the text
/// of the macro input, mapped to the call body by `ranges`, the call body being at
/// [`ProcMacroCallSite::body_offset`] in the file of `call_site`.
pub struct CallSiteSpanLocations {
    call_site: Arc<ProcMacroCallSite>,
    ranges: RangeMap,
    location_used: AtomicBool,
}

impl CallSiteSpanLocations {
    pub fn new(call_site: Arc<ProcMacroCallSite>, ranges: RangeMap) -> CallSiteSpanLocations {
        CallSiteSpanLocations {
            call_site,
            ranges,
            location_used: AtomicBool::new(false),
        }
    }

    /// Whether the macro asked for the location of a span, so its expansion depends on the
    /// location of the macro call.
    pub fn location_used(&self) -> bool {
        self.location_used.load(Ordering::Relaxed)
    }

    /// The offset in the file of the offset `offset` of the macro input. Spans that are not
    /// from the input (e.g. the call site span) are at the start of the call body.
    fn file_offset(&self, offset: u32, stick_to: StickTo) -> u32 {
        let in_body = self
            .ranges
            .map_offset_from_expansion_to_call_body(offset, stick_to)
            .unwrap_or(0);
        self.call_site.body_offset + in_body
    }

    fn file_range(&self, start: u32, end: u32) -> Option<Range<u32>> {
        let start = self
            .ranges
            .map_offset_from_expansion_to_call_body(start, StickTo::Right)?;
        let end = self
            .ranges
            .map_offset_from_expansion_to_call_body(end, StickTo::Left)?;
        let base = self.call_site.body_offset;
        (start <= end).then_some(base + start..base + end)
    }

    fn path(&self) -> String {
        self.call_site.path.to_string()
    }
}

impl SpanQueries for CallSiteSpanLocations {
    fn answer(&self, request: &SubRequest) -> SubResponse {
        let response = match *request {
            SubRequest::FilePath { .. } => SubResponse::FilePath { name: self.path() },
            SubRequest::LocalFilePath { .. } => SubResponse::LocalFilePath {
                name: Some(self.path()),
            },
            SubRequest::LineColumn { offset, .. } => {
                let (line, column) = self
                    .call_site
                    .line_column(self.file_offset(offset, StickTo::Right));
                SubResponse::LineColumn { line, column }
            }
            SubRequest::ByteRange { start, end, .. } => {
                let range = self.file_range(start, end).unwrap_or_else(|| {
                    let offset = self.file_offset(start, StickTo::Right);
                    offset..offset
                });
                SubResponse::ByteRange {
                    range: range.start as usize..range.end as usize,
                }
            }
            SubRequest::SourceText { start, end, .. } => SubResponse::SourceText {
                text: self.file_range(start, end).and_then(|range| {
                    self.call_site
                        .text
                        .get(range.start as usize..range.end as usize)
                        .map(str::to_owned)
                }),
            },
            _ => return answer_without_location(request),
        };
        self.location_used.store(true, Ordering::Relaxed);
        response
    }
}

const MESSAGE_REQUEST: u32 = 0;
const MESSAGE_RESPONSE: u32 = 1;
const MESSAGE_SUB_REQUEST: u32 = 2;
const MESSAGE_SUB_RESPONSE: u32 = 3;

/// A message of the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerMessage {
    Response(Response),
    SubRequest(SubRequest),
}

/// Sends `request` and answers the questions of the server with `queries` until the server
/// responds.
pub fn send_request(
    stdin: &mut impl Write,
    stdout: &mut impl BufRead,
    request: &Request,
    queries: &dyn SpanQueries,
) -> io::Result<Response> {
    write_frame(stdin, &encode_request(request))?;
    loop {
        match read_message(stdout)? {
            ServerMessage::Response(response) => return Ok(response),
            ServerMessage::SubRequest(sub_request) => {
                let answer = queries.answer(&sub_request);
                write_frame(stdin, &encode_sub_response(&answer))?;
            }
        }
    }
}

fn write_frame(out: &mut impl Write, message: &[u8]) -> io::Result<()> {
    out.write_all(&cobs_encode(message))?;
    out.flush()
}

fn read_message(input: &mut impl BufRead) -> io::Result<ServerMessage> {
    let mut frame = Vec::new();
    let read = input.read_until(0, &mut frame)?;
    if read == 0 || frame.last() != Some(&0) {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    frame.pop();
    decode_server_message(&cobs_decode(&frame)?)
}

pub fn encode_request(request: &Request) -> Vec<u8> {
    let mut e = Encoder::default();
    e.u32(MESSAGE_REQUEST);
    match request {
        Request::ExpandMacro {
            macro_body,
            macro_name,
            attributes,
            lib,
            env,
            current_dir,
            has_global_spans,
            span_data_table,
        } => {
            e.u32(1);
            e.str(lib);
            let pairs: Vec<(&str, &str)> = env
                .iter()
                .filter_map(|it| match it.as_slice() {
                    [key, value] => Some((key.as_str(), value.as_str())),
                    _ => None,
                })
                .collect();
            e.usize(pairs.len());
            for (key, value) in pairs {
                e.str(key);
                e.str(value);
            }
            e.option(current_dir.as_deref(), Encoder::str);
            e.flat_tree(macro_body);
            e.str(macro_name);
            e.option(attributes.as_ref(), Encoder::flat_tree);
            let globals = has_global_spans.unwrap_or(ExpnGlobals {
                def_site: 0,
                call_site: 0,
                mixed_site: 0,
            });
            e.u32(globals.def_site);
            e.u32(globals.call_site);
            e.u32(globals.mixed_site);
            e.u32s(span_data_table);
        }
        Request::ApiVersionCheck {} => e.u32(2),
        Request::SetConfig(config) => {
            e.u32(3);
            e.span_mode(config.span_mode);
        }
    }
    e.buf
}

pub fn encode_sub_response(response: &SubResponse) -> Vec<u8> {
    let mut e = Encoder::default();
    e.u32(MESSAGE_SUB_RESPONSE);
    match response {
        SubResponse::FilePath { name } => {
            e.u32(0);
            e.str(name);
        }
        SubResponse::SourceText { text } => {
            e.u32(1);
            e.option(text.as_deref(), Encoder::str);
        }
        SubResponse::LocalFilePath { name } => {
            e.u32(2);
            e.option(name.as_deref(), Encoder::str);
        }
        SubResponse::LineColumn { line, column } => {
            e.u32(3);
            e.u32(*line);
            e.u32(*column);
        }
        SubResponse::ByteRange { range } => {
            e.u32(4);
            e.usize(range.start);
            e.usize(range.end);
        }
        SubResponse::SpanSource {
            file_id,
            ast_id,
            start,
            end,
            ctx,
        } => {
            e.u32(5);
            for it in [file_id, ast_id, start, end, ctx] {
                e.u32(*it);
            }
        }
        SubResponse::SpanParent { parent } => {
            e.u32(6);
            e.option(parent.as_ref(), |e, &(file_id, ast_id, start, end, ctx)| {
                for it in [file_id, ast_id, start, end, ctx] {
                    e.u32(it);
                }
            });
        }
        SubResponse::SpanJoin { span } => {
            e.u32(7);
            e.option(span.as_ref(), |e, span| {
                for it in [span.ast_id, span.start, span.end, span.ctx] {
                    e.u32(it);
                }
            });
        }
    }
    e.buf
}

pub fn decode_server_message(bytes: &[u8]) -> io::Result<ServerMessage> {
    let mut d = Decoder { bytes, pos: 0 };
    let message = match d.u32()? {
        MESSAGE_RESPONSE => ServerMessage::Response(decode_response(&mut d)?),
        MESSAGE_SUB_REQUEST => ServerMessage::SubRequest(decode_sub_request(&mut d)?),
        other => return Err(invalid_data(format!("unexpected message kind {other}"))),
    };
    if d.pos != bytes.len() {
        return Err(invalid_data("trailing bytes in a message"));
    }
    Ok(message)
}

fn decode_response(d: &mut Decoder<'_>) -> io::Result<Response> {
    Ok(match d.u32()? {
        0 => return Err(invalid_data("unexpected `ListMacros` response")),
        1 => Response::ApiVersionCheck(i64::from(d.u32()?)),
        2 => Response::SetConfig(ServerConfig {
            span_mode: d.span_mode()?,
        }),
        3 => Response::ExpandMacroExtended(match d.u32()? {
            0 => {
                let tree = d.flat_tree()?;
                let span_data_table = d.u32s()?;
                let tracked_env_vars = d.usize()?;
                for _ in 0..tracked_env_vars {
                    d.str()?;
                    d.option(Decoder::str)?;
                }
                let tracked_paths = d.seq(Decoder::str)?;
                Ok(ExpandMacroExtended {
                    tree,
                    span_data_table,
                    tracked_paths,
                })
            }
            1 => Err(PanicMessage { message: d.str()? }),
            other => return Err(invalid_data(format!("invalid `Result` variant {other}"))),
        }),
        other => return Err(invalid_data(format!("unknown response {other}"))),
    })
}

fn decode_sub_request(d: &mut Decoder<'_>) -> io::Result<SubRequest> {
    Ok(match d.u32()? {
        0 => SubRequest::FilePath { file_id: d.u32()? },
        1 => SubRequest::SourceText {
            file_id: d.u32()?,
            ast_id: d.u32()?,
            start: d.u32()?,
            end: d.u32()?,
        },
        2 => SubRequest::LocalFilePath { file_id: d.u32()? },
        3 => SubRequest::LineColumn {
            file_id: d.u32()?,
            ast_id: d.u32()?,
            offset: d.u32()?,
        },
        4 => SubRequest::ByteRange {
            file_id: d.u32()?,
            ast_id: d.u32()?,
            start: d.u32()?,
            end: d.u32()?,
        },
        5 => SubRequest::SpanSource {
            file_id: d.u32()?,
            ast_id: d.u32()?,
            start: d.u32()?,
            end: d.u32()?,
            ctx: d.u32()?,
        },
        6 => SubRequest::SpanParent {
            file_id: d.u32()?,
            ast_id: d.u32()?,
            start: d.u32()?,
            end: d.u32()?,
            ctx: d.u32()?,
        },
        7 => {
            let file_id = d.u32()?;
            let mut span = || -> io::Result<JoinedSpan> {
                Ok(JoinedSpan {
                    ast_id: d.u32()?,
                    start: d.u32()?,
                    end: d.u32()?,
                    ctx: d.u32()?,
                })
            };
            let first = span()?;
            let second = span()?;
            SubRequest::SpanJoin {
                file_id,
                first,
                second,
            }
        }
        other => return Err(invalid_data(format!("unknown sub-request {other}"))),
    })
}

fn invalid_data(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

/// The postcard serialization: unsigned integers are LEB128 varints, enum variants are
/// varint indices, sequences and strings are prefixed with their varint length, and options
/// with a `0`/`1` byte.
#[derive(Default)]
struct Encoder {
    buf: Vec<u8>,
}

impl Encoder {
    fn varint(&mut self, mut value: u64) {
        loop {
            let byte = (value & 0x7f) as u8;
            value >>= 7;
            if value == 0 {
                self.buf.push(byte);
                return;
            }
            self.buf.push(byte | 0x80);
        }
    }

    fn u32(&mut self, value: u32) {
        self.varint(u64::from(value));
    }

    fn usize(&mut self, value: usize) {
        self.varint(value as u64);
    }

    fn str(&mut self, value: &str) {
        self.usize(value.len());
        self.buf.extend_from_slice(value.as_bytes());
    }

    fn u32s(&mut self, values: &[u32]) {
        self.usize(values.len());
        for &value in values {
            self.u32(value);
        }
    }

    fn option<T>(&mut self, value: Option<T>, encode: impl FnOnce(&mut Encoder, T)) {
        match value {
            Some(value) => {
                self.buf.push(1);
                encode(self, value);
            }
            None => self.buf.push(0),
        }
    }

    fn span_mode(&mut self, mode: SpanMode) {
        self.u32(match mode {
            SpanMode::Id => 0,
            SpanMode::RustAnalyzer => 1,
        });
    }

    fn flat_tree(&mut self, tree: &FlatTree) {
        self.u32s(&tree.subtree);
        self.u32s(&tree.literal);
        self.u32s(&tree.punct);
        self.u32s(&tree.ident);
        self.u32s(&tree.token_tree);
        self.usize(tree.text.len());
        for text in &tree.text {
            self.str(text);
        }
    }
}

struct Decoder<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl Decoder<'_> {
    fn byte(&mut self) -> io::Result<u8> {
        let byte = *self
            .bytes
            .get(self.pos)
            .ok_or_else(|| invalid_data("unexpected end of a message"))?;
        self.pos += 1;
        Ok(byte)
    }

    fn varint(&mut self) -> io::Result<u64> {
        let mut value = 0u64;
        for shift in (0..64).step_by(7) {
            let byte = self.byte()?;
            value |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Ok(value);
            }
        }
        Err(invalid_data("varint is too long"))
    }

    fn u32(&mut self) -> io::Result<u32> {
        u32::try_from(self.varint()?).map_err(|_| invalid_data("u32 overflow"))
    }

    fn usize(&mut self) -> io::Result<usize> {
        usize::try_from(self.varint()?).map_err(|_| invalid_data("usize overflow"))
    }

    fn str(&mut self) -> io::Result<String> {
        let len = self.usize()?;
        let end = self
            .pos
            .checked_add(len)
            .filter(|it| *it <= self.bytes.len())
            .ok_or_else(|| invalid_data("string out of bounds"))?;
        let value = std::str::from_utf8(&self.bytes[self.pos..end])
            .map_err(|_| invalid_data("invalid UTF-8"))?
            .to_owned();
        self.pos = end;
        Ok(value)
    }

    fn seq<T>(&mut self, mut decode: impl FnMut(&mut Self) -> io::Result<T>) -> io::Result<Vec<T>> {
        let len = self.usize()?;
        // Every element takes at least one byte
        if len > self.bytes.len() - self.pos {
            return Err(invalid_data("sequence out of bounds"));
        }
        (0..len).map(|_| decode(self)).collect()
    }

    fn u32s(&mut self) -> io::Result<Vec<u32>> {
        self.seq(Decoder::u32)
    }

    fn option<T>(
        &mut self,
        decode: impl FnOnce(&mut Self) -> io::Result<T>,
    ) -> io::Result<Option<T>> {
        match self.byte()? {
            0 => Ok(None),
            1 => decode(self).map(Some),
            other => Err(invalid_data(format!("invalid `Option` tag {other}"))),
        }
    }

    fn span_mode(&mut self) -> io::Result<SpanMode> {
        match self.u32()? {
            0 => Ok(SpanMode::Id),
            1 => Ok(SpanMode::RustAnalyzer),
            other => Err(invalid_data(format!("unknown span mode {other}"))),
        }
    }

    fn flat_tree(&mut self) -> io::Result<FlatTree> {
        Ok(FlatTree {
            subtree: self.u32s()?,
            literal: self.u32s()?,
            punct: self.u32s()?,
            ident: self.u32s()?,
            token_tree: self.u32s()?,
            text: self.seq(Decoder::str)?,
        })
    }
}

/// Consistent Overhead Byte Stuffing: removes zero bytes from `data` so that a zero byte can
/// terminate the frame.
fn cobs_encode(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + data.len() / 254 + 2);
    let mut code_index = 0;
    let mut code = 1u8;
    out.push(0);
    for &byte in data {
        if byte != 0 {
            out.push(byte);
            code += 1;
        }
        if byte == 0 || code == 0xff {
            out[code_index] = code;
            code_index = out.len();
            out.push(0);
            code = 1;
        }
    }
    out[code_index] = code;
    out.push(0);
    out
}

/// Decodes a COBS frame without its terminating zero byte.
fn cobs_decode(frame: &[u8]) -> io::Result<Vec<u8>> {
    let mut out = Vec::with_capacity(frame.len());
    let mut index = 0;
    while index < frame.len() {
        let code = frame[index];
        if code == 0 {
            return Err(invalid_data("zero byte inside a COBS frame"));
        }
        let end = index + usize::from(code);
        if end > frame.len() {
            return Err(invalid_data("truncated COBS frame"));
        }
        out.extend_from_slice(&frame[index + 1..end]);
        index = end;
        if code != 0xff && index < frame.len() {
            out.push(0);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use camino::Utf8PathBuf;

    use super::*;
    use crate::macros::range_map::MappedTextRange;

    #[test]
    fn cobs_round_trip() {
        let long: Vec<u8> = (0..600).map(|it| (it % 255 + 1) as u8).collect();
        let samples: [&[u8]; 6] = [b"", b"\0", b"\0\0", b"ab\0c\0", &[1; 254], &long];
        for sample in samples {
            let encoded = cobs_encode(sample);
            assert_eq!(encoded.last(), Some(&0));
            assert!(!encoded[..encoded.len() - 1].contains(&0));
            assert_eq!(cobs_decode(&encoded[..encoded.len() - 1]).unwrap(), sample);
        }
        assert_eq!(cobs_encode(b"\x11\x22\0\x33"), b"\x03\x11\x22\x02\x33\0");
    }

    #[test]
    fn requests_are_postcard_encoded() {
        assert_eq!(encode_request(&Request::ApiVersionCheck {}), [0, 2]);
        let config = ServerConfig {
            span_mode: SpanMode::RustAnalyzer,
        };
        assert_eq!(encode_request(&Request::SetConfig(config)), [0, 3, 1]);
        let request = Request::ExpandMacro {
            macro_body: FlatTree {
                subtree: vec![300],
                text: vec!["a".to_owned()],
                ..FlatTree::default()
            },
            macro_name: "m".to_owned(),
            attributes: None,
            lib: "/l".to_owned(),
            env: vec![vec!["K".to_owned(), "V".to_owned()]],
            current_dir: Some("/d".to_owned()),
            has_global_spans: Some(ExpnGlobals {
                def_site: 1,
                call_site: 2,
                mixed_site: 3,
            }),
            span_data_table: vec![7],
        };
        assert_eq!(
            encode_request(&request),
            [
                0, 1, // Request::ExpandMacro
                2, b'/', b'l', // lib
                1, 1, b'K', 1, b'V', // env
                1, 2, b'/', b'd', // current_dir
                1, 0xac, 0x02, 0, 0, 0, 0, 1, 1, b'a', // macro_body
                1, b'm', // macro_name
                0,    // attributes
                1, 2, 3, // has_global_spans
                1, 7, // span_data_table
            ]
        );
    }

    #[test]
    fn responses_are_postcard_decoded() {
        assert_eq!(
            decode_server_message(&[1, 1, 6]).unwrap(),
            ServerMessage::Response(Response::ApiVersionCheck(6))
        );
        let expansion = [
            1, 3, 0, // Response::ExpandMacro(Ok)
            0, 0, 0, 1, 5, 0, 1, 1, b'x', // tree
            2, 1, 2, // span_data_table
            1, 1, b'E', 1, 1, b'v', // tracked_env_vars
            1, 2, b'/', b'p', // tracked_paths
        ];
        assert_eq!(
            decode_server_message(&expansion).unwrap(),
            ServerMessage::Response(Response::ExpandMacroExtended(Ok(ExpandMacroExtended {
                tree: FlatTree {
                    ident: vec![5],
                    text: vec!["x".to_owned()],
                    ..FlatTree::default()
                },
                span_data_table: vec![1, 2],
                tracked_paths: vec!["/p".to_owned()],
            })))
        );
        assert_eq!(
            decode_server_message(&[1, 3, 1, 2, b'n', b'o']).unwrap(),
            ServerMessage::Response(Response::ExpandMacroExtended(Err(PanicMessage {
                message: "no".to_owned()
            })))
        );
        assert_eq!(
            decode_server_message(&[2, 3, 0, 0, 0x80, 0x01]).unwrap(),
            ServerMessage::SubRequest(SubRequest::LineColumn {
                file_id: 0,
                ast_id: 0,
                offset: 128
            })
        );
        assert!(decode_server_message(&[1, 1]).is_err());
        assert!(decode_server_message(&[1, 1, 6, 0]).is_err());
    }

    #[test]
    fn answers_span_questions_during_a_request() {
        let call_site = Arc::new(ProcMacroCallSite {
            path: Utf8PathBuf::from("/pkg/src/main.rs"),
            text: Arc::from("// header\nlocation!(abc);\n"),
            body_offset: 20,
        });
        let queries = CallSiteSpanLocations::new(
            call_site,
            RangeMap::from_range(MappedTextRange::new(0, 0, 3)),
        );
        let mut server_output = Vec::new();
        for message in [
            [MESSAGE_SUB_REQUEST as u8, 2, 0].as_slice(),
            &[MESSAGE_SUB_REQUEST as u8, 3, 0, 0, 1],
            &[MESSAGE_SUB_REQUEST as u8, 1, 0, 0, 0, 3],
            &[MESSAGE_RESPONSE as u8, 1, 6],
        ] {
            server_output.extend(cobs_encode(message));
        }
        let mut stdin = Vec::new();
        let response = send_request(
            &mut stdin,
            &mut Cursor::new(server_output),
            &Request::ApiVersionCheck {},
            &queries,
        )
        .unwrap();
        assert_eq!(response, Response::ApiVersionCheck(6));
        assert!(queries.location_used());

        let mut frames = stdin.split(|it| *it == 0).filter(|it| !it.is_empty());
        let mut next = || cobs_decode(frames.next().unwrap()).unwrap();
        assert_eq!(next(), [MESSAGE_REQUEST as u8, 2]);
        let mut expected = Encoder::default();
        expected.u32(MESSAGE_SUB_RESPONSE);
        expected.u32(2);
        expected.option(Some("/pkg/src/main.rs"), Encoder::str);
        assert_eq!(next(), expected.buf);
        assert_eq!(next(), [MESSAGE_SUB_RESPONSE as u8, 3, 2, 12]);
        let mut expected = Encoder::default();
        expected.u32(MESSAGE_SUB_RESPONSE);
        expected.u32(1);
        expected.option(Some("abc"), Encoder::str);
        assert_eq!(next(), expected.buf);
    }
}
