//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/DocsLowering.kt

use rover_syntax::builder::PsiBuilder;
use rover_syntax::doc_syntax::RsDocKind;
use rover_syntax::escapes::escape_rust_into;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::parser::util::UtilPsiBuilderExt;
use rover_syntax::parser::{create_adapted_rust_psi_builder, create_rust_psi_builder};
use rover_syntax::token_type::RS_DOC_COMMENTS;

use crate::macros::decl::MacroExpansionMarks;
use crate::macros::range_map::{MappedTextRange, RangeMap, merge_add};

/// Lowering of doc comments (`/// foo`) to the attributes they stand for (`#[doc="foo"]`), as
/// macros see them.
pub trait DocsLoweringExt: Sized {
    /// A builder (with the adapted lexer of macro call bodies) over the text with lowered doc
    /// comments, and the mapping of its ranges to the original text.
    fn lower_doc_comments_to_adapted_psi_builder(self) -> (PsiBuilder, RangeMap);

    /// A builder over the text with lowered doc comments, and the mapping of its ranges to the
    /// original text.
    fn lower_doc_comments_to_psi_builder(self) -> (PsiBuilder, RangeMap);

    /// The text of the builder with doc comments lowered to `#[doc]` attributes, and the
    /// mapping of its ranges to the original text. `None` if there are no doc comments.
    fn lower_doc_comments(&self) -> Option<(String, RangeMap)>;
}

impl DocsLoweringExt for PsiBuilder {
    fn lower_doc_comments_to_adapted_psi_builder(self) -> (PsiBuilder, RangeMap) {
        match self.lower_doc_comments() {
            Some((text, ranges)) => (create_adapted_rust_psi_builder(&text), ranges),
            None => {
                let ranges = default_range_map(&self);
                (self, ranges)
            }
        }
    }

    fn lower_doc_comments_to_psi_builder(self) -> (PsiBuilder, RangeMap) {
        match self.lower_doc_comments() {
            Some((text, ranges)) => (create_rust_psi_builder(&text), ranges),
            None => {
                let ranges = default_range_map(&self);
                (self, ranges)
            }
        }
    }

    fn lower_doc_comments(&self) -> Option<(String, RangeMap)> {
        if !has_doc_comments(self) {
            return None;
        }

        MacroExpansionMarks::DOCS_LOWERING.hit();

        let mut sb = String::with_capacity(self.original_text().len() * 11 / 10);
        let mut ranges = Vec::new();

        let mut i = 0;
        while let Some(token) = self.raw_lookup(i) {
            let text = self.raw_lookup_text(i);
            let start = self.raw_token_type_start(i);
            i += 1;

            if let Some(kind) = SyntaxKind::from_raw(token).and_then(RsDocKind::of) {
                let attr_prefix = match kind {
                    RsDocKind::InnerBlock | RsDocKind::InnerEol => "#!",
                    _ => "#",
                };
                if kind.is_block() {
                    sb.push_str(attr_prefix);
                    sb.push_str("[doc=\"");
                    let text = text.strip_prefix(kind.prefix()).unwrap_or(text);
                    let text = text.strip_suffix(kind.suffix()).unwrap_or(text);
                    escape_rust_into(text, &mut sb, true);
                    sb.push_str("\"]\n");
                } else {
                    for comment in text.split('\n') {
                        sb.push_str(attr_prefix);
                        sb.push_str("[doc=\"");
                        let comment = comment.trim_start();
                        let comment = comment.strip_prefix(kind.prefix()).unwrap_or(comment);
                        escape_rust_into(comment, &mut sb, true);
                        sb.push_str("\"]\n");
                    }
                }
            } else {
                merge_add(
                    &mut ranges,
                    MappedTextRange::new(start as u32, sb.len() as u32, text.len() as u32),
                );
                sb.push_str(text);
            }
        }

        Some((sb, RangeMap::new(ranges)))
    }
}

fn has_doc_comments(builder: &PsiBuilder) -> bool {
    let mut i = 0;
    while let Some(token) = builder.raw_lookup(i) {
        if RS_DOC_COMMENTS.contains(token) {
            return true;
        }
        i += 1;
    }
    false
}

fn default_range_map(builder: &PsiBuilder) -> RangeMap {
    let text = builder.original_text();
    if text.is_empty() {
        RangeMap::EMPTY
    } else {
        RangeMap::from_range(MappedTextRange::new(0, 0, text.len() as u32))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lowers_doc_comments() {
        let builder = create_rust_psi_builder("/// a \"b\"\nfn f() {}");
        let (text, ranges) = builder
            .lower_doc_comments()
            .expect("invariant: the text has doc comments");
        assert_eq!(text, "#[doc=\" a \\\"b\\\"\"]\n\nfn f() {}");
        assert_eq!(ranges.ranges().len(), 1);
        assert_eq!(ranges.ranges()[0].src_offset, 9);
    }

    #[test]
    fn lowers_doc_comments_with_backslashes() {
        let builder = create_rust_psi_builder("/// a \\\n/** [\\\"] */\nfn f() {}");
        let (text, _) = builder
            .lower_doc_comments()
            .expect("invariant: the text has doc comments");
        assert_eq!(
            text,
            "#[doc=\" a \\\\\"]\n\n#[doc=\" [\\\\\\\"] \"]\n\nfn f() {}"
        );
    }

    #[test]
    fn no_doc_comments() {
        let builder = create_rust_psi_builder("// a\nfn f() {}");
        assert!(builder.lower_doc_comments().is_none());
        let (_, ranges) = builder.lower_doc_comments_to_psi_builder();
        assert_eq!(ranges.ranges()[0].length, 14);
    }
}
