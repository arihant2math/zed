//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/annotator/RsMacroExpansionHighlightingPass.kt

use rover_base::ids::FileId;
use rover_base::text::TextRange;
use rover_core::crate_::CrateRef;
use rover_core::macros::macro_highlighting_util::MacroCallPreparedForHighlighting;
use rover_db::RoverDb;
use rover_syntax::red::SyntaxElement;

use crate::annotator::format::RsFormatMacroAnnotator;
use crate::annotator::rs_attr_highlighting_annotator::RsAttrHighlightingAnnotator;
use crate::annotator::rs_edition2018_keywords_annotator::RsEdition2018KeywordsAnnotator;
use crate::annotator::rs_error_annotator::RsErrorAnnotator;
use crate::annotator::rs_highlighting_mutable_annotator::RsHighlightingMutableAnnotator;
use crate::annotator::rs_unsafe_expression_annotator::RsUnsafeExpressionAnnotator;
use crate::framework::annotator::{Annotation, Annotator};

/// The registry key switching the highlighting of macro call bodies by their expansions.
pub const MACRO_HIGHLIGHTING_ENABLED_KEY: &str = "org.rust.lang.highlight.macro.body";

/// Creates the macro expansion highlighting passes of files with changes.
#[derive(Debug, Clone, Copy)]
pub struct RsMacroExpansionHighlightingPassFactory {
    /// The value of [`MACRO_HIGHLIGHTING_ENABLED_KEY`].
    pub macro_highlighting_enabled: bool,
}

impl Default for RsMacroExpansionHighlightingPassFactory {
    fn default() -> RsMacroExpansionHighlightingPassFactory {
        RsMacroExpansionHighlightingPassFactory {
            macro_highlighting_enabled: true,
        }
    }
}

impl RsMacroExpansionHighlightingPassFactory {
    /// A pass over the `dirty_range` of the file, if the new macro expansion engine is enabled.
    pub fn create_highlighting_pass(
        &self,
        db: &RoverDb,
        file_id: FileId,
        dirty_range: Option<TextRange>,
    ) -> Option<RsMacroExpansionHighlightingPass> {
        todo!()
    }
}

/// Highlights macro call bodies (of function-like and attribute macros intersecting the
/// restricted range) by running annotators on their expansions and mapping the annotations
/// back to the call bodies.
pub struct RsMacroExpansionHighlightingPass {
    file_id: FileId,
    restricted_range: TextRange,
    results: Vec<Annotation>,
}

impl RsMacroExpansionHighlightingPass {
    pub fn new(file_id: FileId, restricted_range: TextRange) -> RsMacroExpansionHighlightingPass {
        RsMacroExpansionHighlightingPass {
            file_id,
            restricted_range,
            results: Vec::new(),
        }
    }

    pub fn file_id(&self) -> FileId {
        self.file_id
    }

    /// The range whose highlights the results replace.
    pub fn restricted_range(&self) -> TextRange {
        self.restricted_range
    }

    pub fn results(&self) -> &[Annotation] {
        &self.results
    }

    pub fn into_results(self) -> Vec<Annotation> {
        self.results
    }

    /// The annotators run on the expansions of declarative macros, and those run on the
    /// expansions of attribute macros.
    fn create_annotators() -> (Vec<&'static dyn Annotator>, Vec<&'static dyn Annotator>) {
        let annotators_for_decl_macros: Vec<&'static dyn Annotator> = vec![
            &RsEdition2018KeywordsAnnotator,
            &RsAttrHighlightingAnnotator,
            &RsHighlightingMutableAnnotator,
            &RsFormatMacroAnnotator,
        ];
        let mut annotators_for_attr_macros = annotators_for_decl_macros.clone();
        annotators_for_attr_macros.push(&RsErrorAnnotator);
        annotators_for_attr_macros.push(&RsUnsafeExpressionAnnotator);
        (annotators_for_decl_macros, annotators_for_attr_macros)
    }

    pub fn do_collect_information(&mut self, db: &RoverDb) {
        todo!()
    }

    /// Adds `ann` (an annotation of the expansion of `macro_`) at each range of the call body it
    /// maps to, keeping the quick fixes that support macros.
    fn map_and_collect_annotation(
        &mut self,
        db: &RoverDb,
        macro_: &MacroCallPreparedForHighlighting,
        ann: Annotation,
    ) {
        todo!()
    }

    /// Highlights the ranges of the call body mapped from `cfg_disabled_elements` whose
    /// expansion elements are all disabled by `cfg`.
    fn highlight_cfg_disabled_ranges(
        &mut self,
        db: &RoverDb,
        crate_: &CrateRef,
        macro_: &MacroCallPreparedForHighlighting,
        cfg_disabled_elements: &[SyntaxElement],
    ) {
        todo!()
    }
}

/// A copy of `info` at `new_range`, without its quick fixes.
fn copy_with_range(info: &Annotation, new_range: TextRange) -> Annotation {
    let mut copy = Annotation::new(new_range, info.severity, info.message.clone());
    copy.tooltip = info.tooltip.clone();
    copy.highlight_kind = info.highlight_kind;
    copy.text_attributes = info.text_attributes;
    copy.error_code = info.error_code.clone();
    copy.after_end_of_line = info.after_end_of_line;
    copy.needs_update_on_typing = info.needs_update_on_typing;
    copy
}
