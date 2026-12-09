//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/DocsLowering.kt

use rover_syntax::builder::PsiBuilder;
use rover_syntax::parser::{create_adapted_rust_psi_builder, create_rust_psi_builder};

use crate::macros::range_map::{MappedTextRange, RangeMap};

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
        todo!()
    }
}

fn default_range_map(builder: &PsiBuilder) -> RangeMap {
    let text = builder.original_text();
    if text.is_empty() {
        RangeMap::EMPTY
    } else {
        RangeMap::from_range(MappedTextRange::new(0, 0, text.len() as u32))
    }
}
