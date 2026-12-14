//! A compact encoding of the green tree of a parsed file, without its text: decoding it with
//! the text of the file gives the tree parsing the text gives, much faster than parsing.
//!
//! Lazily parsed nodes are stored unparsed, as their lexemes, whether or not they were parsed
//! when the tree was encoded.

use rover_base::ids::FileId;
use rover_base::text::TextSize;

use super::{Parse, RsFile, parse_lazy_node};
use crate::generated::SyntaxKind;
use crate::green::{GreenElement, GreenNode, GreenNodeBuilder, RawSyntaxKind};
use crate::red::TreeOrigin;

/// Bumped whenever the encoding changes.
pub const TREE_ENCODING_VERSION: u32 = 1;

const TOKEN: u32 = 0;
const NODE: u32 = 1;
const ERROR_NODE: u32 = 2;
const LAZY_NODE: u32 = 3;
const TAG_BITS: u32 = 2;

/// Encodes the tree of `parse`, a file parsed by [`super::parse_file`].
pub fn encode_file_tree(parse: &Parse<RsFile>) -> Vec<u8> {
    let mut out = Vec::new();
    encode_node(parse.green(), &mut out);
    out
}

/// The parse of the physical file `file_id` with `text` whose tree [`encode_file_tree`] encoded
/// as `bytes`, `None` if `bytes` is not the encoding of a tree of `text`.
pub fn decode_file_tree(text: &str, file_id: FileId, bytes: &[u8]) -> Option<Parse<RsFile>> {
    let mut decoder = Decoder {
        bytes,
        text,
        offset: 0,
        builder: GreenNodeBuilder::new(),
    };
    decoder.element()?;
    if !decoder.bytes.is_empty() || decoder.offset != text.len() {
        return None;
    }
    let root = decoder.builder.finish()?;
    (root.kind() == SyntaxKind::FILE.raw()).then(|| Parse::new(root, TreeOrigin::Physical(file_id)))
}

fn encode_node(node: &GreenNode, out: &mut Vec<u8>) {
    let kind = u32::from(node.kind().0);
    if let Some(lazy) = node.lazy() {
        write_u32(out, kind << TAG_BITS | LAZY_NODE);
        write_u32(out, lazy.lexemes().len() as u32);
        for &(kind, len) in lazy.lexemes() {
            write_u32(out, u32::from(kind.0));
            write_u32(out, u32::from(len));
        }
        return;
    }
    match node.error_message() {
        Some(message) => {
            write_u32(out, kind << TAG_BITS | ERROR_NODE);
            write_u32(out, message.len() as u32);
            out.extend_from_slice(message.as_bytes());
        }
        None => write_u32(out, kind << TAG_BITS | NODE),
    }
    let children = node.children();
    write_u32(out, children.len() as u32);
    for child in children {
        match &child.element {
            GreenElement::Node(node) => encode_node(node, out),
            GreenElement::Token(token) => {
                write_u32(out, u32::from(token.kind().0) << TAG_BITS | TOKEN);
                write_u32(out, u32::from(token.text_len()));
            }
        }
    }
}

fn write_u32(out: &mut Vec<u8>, mut value: u32) {
    while value >= 0x80 {
        out.push(value as u8 | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

struct Decoder<'a> {
    bytes: &'a [u8],
    text: &'a str,
    offset: usize,
    builder: GreenNodeBuilder,
}

impl<'a> Decoder<'a> {
    fn element(&mut self) -> Option<()> {
        let header = self.u32()?;
        let kind = RawSyntaxKind(u16::try_from(header >> TAG_BITS).ok()?);
        match header & ((1 << TAG_BITS) - 1) {
            TOKEN => {
                let len = self.u32()? as usize;
                let text = self.text(len)?;
                self.builder.token(kind, text);
            }
            LAZY_NODE => {
                let count = self.u32()? as usize;
                let mut lexemes = Vec::with_capacity(count.min(self.bytes.len() / 2));
                let mut len = 0usize;
                for _ in 0..count {
                    let kind = RawSyntaxKind(u16::try_from(self.u32()?).ok()?);
                    let lexeme_len = self.u32()?;
                    len += lexeme_len as usize;
                    lexemes.push((kind, TextSize::from(lexeme_len)));
                }
                let text = self.text(len)?;
                self.builder
                    .push(GreenNode::new_lazy(kind, text, lexemes, parse_lazy_node));
            }
            tag => {
                if tag == ERROR_NODE {
                    let len = self.u32()? as usize;
                    let message = self.bytes.get(..len)?;
                    self.bytes = &self.bytes[len..];
                    self.builder
                        .start_error_node(kind, std::str::from_utf8(message).ok()?);
                } else {
                    self.builder.start_node(kind);
                }
                for _ in 0..self.u32()? {
                    self.element()?;
                }
                self.builder.finish_node();
            }
        }
        Some(())
    }

    fn text(&mut self, len: usize) -> Option<&'a str> {
        let text = self.text.get(self.offset..self.offset.checked_add(len)?)?;
        self.offset += len;
        Some(text)
    }

    fn u32(&mut self) -> Option<u32> {
        let mut value = 0u32;
        for shift in (0..35).step_by(7) {
            let (&byte, rest) = self.bytes.split_first()?;
            self.bytes = rest;
            value |= u32::from(byte & 0x7F).checked_shl(shift)?;
            if byte & 0x80 == 0 {
                return Some(value);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse_file;

    const TEXT: &str = r#"
//! Docs.
#[derive(Debug)]
pub struct S<T: Clone = u8> { field: T }
impl<T: Clone> S<T> {
    /// A method.
    pub fn get(&self) -> &T { let x = { 1 + 2 }; macro_call!(a, b); &self.field }
}
fn broken( { let = ; }
macro_rules! m { ($e:expr) => { $e }; }
struct Unclosed {
"#;

    fn round_trip(text: &str, parse_lazy: bool) {
        let parse = parse_file(text, FileId(0));
        if parse_lazy {
            let _ = parse.syntax_node().descendants().count();
        }
        let bytes = encode_file_tree(&parse);
        let decoded = decode_file_tree(text, FileId(0), &bytes).unwrap();
        let fresh = parse_file(text, FileId(0));
        assert!(decoded.green() == fresh.green());
        assert_eq!(
            format!("{:?}", decoded.green()),
            format!("{:?}", fresh.green())
        );
        assert_eq!(decoded.origin(), fresh.origin());
        assert_eq!(decoded.syntax_errors(), parse.syntax_errors());
        assert_eq!(decoded.syntax_node().text(), text);
    }

    #[test]
    fn decoding_gives_the_tree_parsing_gives() {
        round_trip(TEXT, false);
        round_trip(TEXT, true);
        round_trip("", false);
    }

    #[test]
    fn rejects_the_encoding_of_another_text() {
        let bytes = encode_file_tree(&parse_file(TEXT, FileId(0)));
        assert!(decode_file_tree(&TEXT[1..], FileId(0), &bytes).is_none());
        assert!(decode_file_tree(&format!("{TEXT} "), FileId(0), &bytes).is_none());
        assert!(decode_file_tree(TEXT, FileId(0), &bytes[..bytes.len() - 1]).is_none());
        assert!(decode_file_tree(TEXT, FileId(0), &[]).is_none());
    }
}
