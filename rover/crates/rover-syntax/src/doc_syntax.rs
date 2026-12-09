//! RustDoc comment syntax: decoration removal and the Markdown-based trees of doc comments.

pub mod i_element_type;
pub mod markdown;
pub mod rs_doc_comment_element_type;
pub mod rs_doc_element_types;
pub mod rs_doc_kind;
pub mod rs_doc_line;
pub mod rs_doc_link_destination_parser;
pub mod rs_doc_token_type;

pub use self::i_element_type::*;
pub use self::markdown::{MarkdownDocument, MarkdownNode};
pub use self::rs_doc_comment_element_type::*;
pub use self::rs_doc_element_types::*;
pub use self::rs_doc_kind::*;
pub use self::rs_doc_line::*;
pub use self::rs_doc_link_destination_parser::*;
pub use self::rs_doc_token_type::*;

#[cfg(test)]
mod tests;
