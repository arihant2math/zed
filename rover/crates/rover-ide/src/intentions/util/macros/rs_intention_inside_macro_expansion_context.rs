//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/util/macros/RsIntentionInsideMacroExpansionContext.kt

use rover_base::text::TextSize;
use rover_core::macros::RangeMap;
use rover_core::psi::rs_file::RsFileBase;
use rover_db::edit::Document;

use crate::framework::editor::{Editor, RangeMarkerId};

/// The state of an intention running on a copy of a macro expansion. The range markers belong to
/// the editor of the original file.
pub struct RsIntentionInsideMacroExpansionContext {
    pub original_file: RsFileBase,
    pub document_copy: Document,
    pub range_map: RangeMap,
    pub root_macro_body_range: RangeMarkerId,
    pub changed_ranges: Vec<RangeMarkerId>,
    pub finished: bool,
    pub broken: bool,
    pub apply_changes_to_original_doc: bool,
}

impl RsIntentionInsideMacroExpansionContext {
    pub fn new(
        original_file: RsFileBase,
        document_copy: Document,
        range_map: RangeMap,
        root_macro_body_range: RangeMarkerId,
    ) -> RsIntentionInsideMacroExpansionContext {
        RsIntentionInsideMacroExpansionContext {
            original_file,
            document_copy,
            range_map,
            root_macro_body_range,
            changed_ranges: Vec::new(),
            finished: false,
            broken: false,
            apply_changes_to_original_doc: true,
        }
    }

    /// The start of the body of the root macro call in the original file, `None` if the range
    /// marker of `original_editor` is no longer valid.
    pub fn root_macro_call_body_offset(&self, original_editor: &Editor) -> Option<TextSize> {
        original_editor
            .marker_range(self.root_macro_body_range)
            .map(|range| range.start())
    }
}
