//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/util/macros/IntentionInMacroUtil.kt

use std::cell::RefCell;

use rover_base::text::{TextRange, TextSize};
use rover_core::macros::{MappedTextRange, RangeMap};
use rover_core::psi::element::AnyRsElement;
use rover_core::psi::rs_file::{RsFile, RsFileBase};
use rover_db::RoverDb;

use super::rs_intention_inside_macro_expansion_context::RsIntentionInsideMacroExpansionContext;
use super::rs_intention_inside_macro_expansion_editor::RsIntentionInsideMacroExpansionEditor;
use crate::framework::editor::{Editor, RangeMarkerId};

thread_local! {
    static MUTABLE_EXPANSION_FILE_COPY: RefCell<Option<RsFile>> = const { RefCell::new(None) };
}

pub struct IntentionInMacroUtil;

impl IntentionInMacroUtil {
    pub fn unwrap_editor(editor: &mut Editor) -> &mut Editor {
        editor.unwrap_editor()
    }

    pub fn is_mutable_expansion_file(file: &RsFile) -> bool {
        MUTABLE_EXPANSION_FILE_COPY.with_borrow(|current| current.as_ref() == Some(file))
    }

    fn with_mutable_expansion_file<T>(file: &RsFile, action: impl FnOnce() -> T) -> T {
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                MUTABLE_EXPANSION_FILE_COPY.set(None);
            }
        }

        MUTABLE_EXPANSION_FILE_COPY.set(Some(file.clone()));
        let _reset = Reset;
        action()
    }

    /// Runs `action` with the editor of the expansion file of `expanded_element` whose caret is
    /// at `caret_offset`, treating the file as mutable.
    pub fn do_action_availability_check_inside_macro_expansion(
        db: &RoverDb,
        original_editor: &mut Editor,
        original_file: &RsFileBase,
        expanded_element: &AnyRsElement,
        caret_offset: TextSize,
        action: impl FnOnce(&mut Editor) -> bool,
    ) -> bool {
        todo!()
    }

    /// Runs `action` on the copy of the expansion file of `expanded_element` and applies the
    /// changes it makes to the macro call body in the original file. `action` receives the
    /// editor of the copy (if there is an original editor) and the element of the copy
    /// corresponding to `expanded_element`, and returns whether the changes should be applied.
    pub fn run_action_inside_macro_expansion_copy(
        db: &RoverDb,
        original_editor: Option<&mut Editor>,
        original_file: &RsFileBase,
        expanded_element: &AnyRsElement,
        action: impl FnOnce(Option<&mut Editor>, &AnyRsElement) -> bool,
    ) {
        todo!()
    }

    fn apply_mapped_change(original_editor: &mut Editor, change: &TextChange) {
        todo!()
    }

    fn map_range_or_offset(ranges: &RangeMap, change: &TextChange) -> Option<TextRange> {
        todo!()
    }

    /// Finishes the action running on the expansion copy `editor_copy` is the editor of: commits
    /// the documents, maps the caret and the selection back to the original editor and marks the
    /// changed ranges to reformat. Does nothing if `editor_copy` is not such an editor.
    pub fn finish_action_in_macro_expansion_copy_editor(db: &RoverDb, editor_copy: &mut Editor) {
        todo!()
    }

    pub fn finish_action_in_macro_expansion_copy_rs_intention_inside_macro_expansion_editor(
        db: &RoverDb,
        editor_copy: &mut RsIntentionInsideMacroExpansionEditor,
    ) {
        let Some(mut context) = editor_copy.context.take() else {
            return;
        };
        Self::finish_action_in_macro_expansion_copy_rs_intention_inside_macro_expansion_context(
            db,
            &mut context,
            Some(editor_copy),
        );
        editor_copy.context = Some(context);
    }

    fn finish_action_in_macro_expansion_copy_rs_intention_inside_macro_expansion_context(
        db: &RoverDb,
        mutable_context: &mut RsIntentionInsideMacroExpansionContext,
        editor_copy: Option<&mut RsIntentionInsideMacroExpansionEditor>,
    ) {
        todo!()
    }

    fn mark_ranges_to_reformat(
        db: &RoverDb,
        original_editor: &mut Editor,
        mapped_changes: &[RangeMarkerId],
        original_file: &RsFileBase,
    ) {
        todo!()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct TextChange {
    range: TextRange,
    new_text: String,
}

impl TextChange {
    fn shift_right(&self, delta: TextSize) -> TextChange {
        TextChange {
            range: self.range + delta,
            new_text: self.new_text.clone(),
        }
    }
}

/// The ranges of a [`RangeMap`] that follow the modifications of the macro expansion copy.
#[derive(Debug, Clone, PartialEq, Eq)]
struct MutableRangeMap {
    ranges: Vec<MappedTextRange>,
}

impl MutableRangeMap {
    fn new(ranges: Vec<MappedTextRange>) -> MutableRangeMap {
        MutableRangeMap { ranges }
    }

    fn range_map(&self) -> RangeMap {
        RangeMap::new(self.ranges.clone())
    }

    fn map_and_apply_change(&mut self, change: &TextChange) -> Option<TextChange> {
        todo!()
    }

    fn text_in_expansion_replaced(&mut self, changed_range: TextRange, new_length: u32) {
        let changed_start = changed_range.start().raw();
        let changed_end = changed_range.end().raw();
        let length_delta = i64::from(new_length) - i64::from(changed_range.len().raw());
        self.ranges.retain_mut(|existing| {
            let existing_range = existing.dst_range();
            if changed_start >= existing_range.end().raw() {
                return true;
            }
            if changed_end <= existing_range.start().raw() {
                let shift = |offset: u32| {
                    u32::try_from(i64::from(offset) + length_delta)
                        .expect("range moved before the start")
                };
                existing.src_offset = shift(existing.src_offset);
                existing.dst_offset = shift(existing.dst_offset);
                return true;
            }
            if existing_range.contains_range(changed_range) {
                let new_length_for_range = i64::from(existing.length) + length_delta;
                return match u32::try_from(new_length_for_range) {
                    Ok(length) if length > 0 => {
                        existing.length = length;
                        true
                    }
                    _ => false,
                };
            }
            false
        });
    }
}
