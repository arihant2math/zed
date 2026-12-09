//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/parser/util.kt

use rover_base::text::TextSize;

use crate::builder::{Frame, Marker, PsiBuilder};
use crate::lexer::{RsLexer, tokenize};
use crate::parser::RUST_PSI_BUILDER_CONFIG;
use crate::parser::rust_parser_util::DEFAULT_FLAGS;

/// Creates a [`PsiBuilder`] over the Rust tokens of `text`.
pub fn create_rust_psi_builder(text: &str) -> PsiBuilder {
    let lexemes =
        tokenize(text, RsLexer::default()).map(|(kind, token)| (kind.raw(), TextSize::of(token)));
    let mut builder = PsiBuilder::new(&RUST_PSI_BUILDER_CONFIG, text, lexemes);
    builder.set_flags(DEFAULT_FLAGS);
    builder
}

/// Creates a [`PsiBuilder`] suitable for calling the generated parsing functions directly,
/// without entering a section first.
pub fn create_adapted_rust_psi_builder(text: &str) -> PsiBuilder {
    let mut builder = create_rust_psi_builder(text);
    builder.state.push_frame(Frame::default());
    builder
}

pub trait UtilPsiBuilderExt {
    /// Runs `action` and rolls the builder back to the state before it.
    fn probe<T>(&mut self, action: impl FnOnce(&mut PsiBuilder) -> T) -> T;

    /// Runs `action`, rolling the builder back if it fails.
    fn rollback_if_false(&mut self, action: impl FnOnce(&mut PsiBuilder) -> bool) -> bool;

    fn clear_frame(&mut self);

    /// The text of the raw lexeme `steps` away from the current one, IntelliJ's
    /// `PsiBuilderUtil.rawTokenText`.
    fn raw_lookup_text(&self, steps: i32) -> &str;
}

impl UtilPsiBuilderExt for PsiBuilder {
    fn probe<T>(&mut self, action: impl FnOnce(&mut PsiBuilder) -> T) -> T {
        let marker = self.mark();
        let result = action(self);
        marker.rollback_to(self);
        result
    }

    fn rollback_if_false(&mut self, action: impl FnOnce(&mut PsiBuilder) -> bool) -> bool {
        let marker = self.mark();
        if action(self) {
            true
        } else {
            marker.rollback_to(self);
            false
        }
    }

    fn clear_frame(&mut self) {
        if let Some(frame) = self.state.current_frame_mut() {
            frame.error_reported_at = -1;
            frame.last_variant_at = -1;
        }
    }

    fn raw_lookup_text(&self, steps: i32) -> &str {
        let start = self.raw_token_type_start(steps);
        let end = self.raw_token_type_start(steps + 1);
        if start == -1 || end == -1 {
            return "";
        }
        self.original_text()
            .get(start as usize..end as usize)
            .unwrap_or_default()
    }
}

pub trait UtilMarkerExt {
    /// Drops the marker if `result` is true and rolls back to it otherwise.
    fn close(self, builder: &mut PsiBuilder, result: bool) -> bool;
}

impl UtilMarkerExt for Marker {
    fn close(self, builder: &mut PsiBuilder, result: bool) -> bool {
        if result {
            self.drop(builder);
        } else {
            self.rollback_to(builder);
        }
        result
    }
}
