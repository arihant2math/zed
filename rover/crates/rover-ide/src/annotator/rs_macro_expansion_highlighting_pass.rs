//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/annotator/RsMacroExpansionHighlightingPass.kt

use std::sync::Arc;

use rover_base::bundle::RsBundle;
use rover_base::cancel::check_canceled_current;
use rover_base::colors::RsColor;
use rover_base::ids::FileId;
use rover_base::text::TextRange;
use rover_core::crate_::{CrateExt, CrateRef};
use rover_core::macros::macro_expansion_manager::{MacroExpansionMode, macro_expansion_manager};
use rover_core::macros::macro_highlighting_util::{
    MacroCallPreparedForHighlighting, MacroHighlightingUtilExt,
};
use rover_core::macros::rs_expanded_element::{
    RsExpandedElementSyntaxTokenExt, map_range_from_expansion_to_call_body,
};
use rover_core::psi::attr_cache::{AttrCache, HashMapCache};
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiNode, RsNode};
use rover_core::psi::ext::{
    AnyRsAttrProcMacroOwner, AnyRsPossibleMacroCall, CfgUtilsExt, RsAttrProcMacroOwner,
    RsElementExt,
};
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsMacroCall;
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use rustc_hash::FxHashSet;

use crate::annotator::annotation_session_ex::AnnotationSessionExAnnotationSessionExt;
use crate::annotator::annotator_base::AnnotatorBase;
use crate::annotator::format::RsFormatMacroAnnotator;
use crate::annotator::rs_attr_highlighting_annotator::RsAttrHighlightingAnnotator;
use crate::annotator::rs_cfg_disabled_code_annotator::RsCfgDisabledCodeAnnotator;
use crate::annotator::rs_edition2018_keywords_annotator::RsEdition2018KeywordsAnnotator;
use crate::annotator::rs_error_annotator::RsErrorAnnotator;
use crate::annotator::rs_highlighting_mutable_annotator::RsHighlightingMutableAnnotator;
use crate::annotator::rs_unsafe_expression_annotator::RsUnsafeExpressionAnnotator;
use crate::framework::action::{ActionContext, LocalQuickFix};
use crate::framework::annotator::{Annotation, AnnotationHolder, AnnotationSession, Annotator};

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
        if !matches!(
            macro_expansion_manager(db).macro_expansion_mode(db),
            MacroExpansionMode::New { .. }
        ) {
            return None;
        }
        if !self.macro_highlighting_enabled {
            return None;
        }
        let restricted_range = dirty_range?;
        Some(RsMacroExpansionHighlightingPass::new(
            file_id,
            restricted_range,
        ))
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
        let Some(file) = RsFile::from_file_id(db, self.file_id) else {
            return;
        };
        let mut macros = Vec::new();
        for node in file.syntax_node(db).syntax().descendants() {
            let Some(call) = macro_call_intersecting(db, &node, self.restricted_range) else {
                continue;
            };
            macros.extend(call.prepare_for_expansion_highlighting(db, None));
        }

        if macros.is_empty() {
            return;
        }

        let crate_ = AnyRsElement::from(file.clone().into_psi_node())
            .containing_crate(db)
            .as_not_fake();
        let (annotators_for_decl_macros, annotators_for_attr_macros) =
            RsMacroExpansionHighlightingPass::create_annotators();

        while let Some(macro_) = macros.pop() {
            let Some(expansion_file_id) = macro_.expansion.file.file_id() else {
                continue;
            };
            let session = AnnotationSession::new(expansion_file_id);
            session.set_current_crate(crate_.clone());
            let mut holder = AnnotationHolder::new(session);
            let annotators = if macro_.is_deeply_attr_macro {
                &annotators_for_attr_macros
            } else {
                &annotators_for_decl_macros
            };
            let mut cfg_disabled_elements = Vec::new();

            for element in macro_.elements_for_highlighting(db) {
                if RsCfgDisabledCodeAnnotator::should_highlight_as_cfs_disabled(
                    db, &element, &holder,
                ) {
                    cfg_disabled_elements.push(element.clone());
                }
                holder.set_current_element(element.text_range());
                for annotator in annotators {
                    check_canceled_current();
                    annotator.annotate(db, &element, &mut holder);
                }

                let SyntaxElement::Node(node) = &element else {
                    continue;
                };
                if let Some(call) = nested_macro_call(db, node) {
                    macros.extend(call.prepare_for_expansion_highlighting(db, Some(&macro_)));
                }
            }

            for ann in holder.into_annotations() {
                self.map_and_collect_annotation(db, &macro_, ann);
            }

            if let Some(crate_) = &crate_
                && RsCfgDisabledCodeAnnotator::is_enabled(db)
            {
                self.highlight_cfg_disabled_ranges(db, crate_, &macro_, &cfg_disabled_elements);
            }
        }
    }

    /// Adds `ann` (an annotation of the expansion of `macro_`) at each range of the call body it
    /// maps to, keeping the quick fixes that support macros.
    fn map_and_collect_annotation(
        &mut self,
        db: &RoverDb,
        macro_: &MacroCallPreparedForHighlighting,
        mut ann: Annotation,
    ) {
        let mapped_ranges = map_range_from_expansion_to_call_body(
            db,
            &macro_.expansion,
            &macro_.macro_call,
            ann.range,
        );
        let fixes: Vec<Arc<dyn LocalQuickFix>> = std::mem::take(&mut ann.fixes)
            .into_iter()
            .filter(|fix| fix.supports_macros())
            .map(Arc::from)
            .collect();
        for mapped_range in mapped_ranges {
            let mut new_ann = copy_with_range(&ann, mapped_range);
            new_ann.fixes = fixes
                .iter()
                .map(|fix| Box::new(SharedFix(fix.clone())) as Box<dyn LocalQuickFix>)
                .collect();
            self.results.push(new_ann);
        }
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
        let Some(file) = RsFile::from_file_id(db, self.file_id) else {
            return;
        };
        let root = file.syntax_node(db).syntax().clone();
        let cache = AttrCache::HashMapCache(HashMapCache::new(Some(crate_.clone())));
        let mut seen = FxHashSet::default();
        let mut mapped_ranges = Vec::new();
        for element in cfg_disabled_elements {
            for range in map_range_from_expansion_to_call_body(
                db,
                &macro_.expansion,
                &macro_.macro_call,
                element.text_range(),
            ) {
                if seen.insert(range) {
                    mapped_ranges.push(range);
                }
            }
        }

        for mapped_range in mapped_ranges {
            let Some(token) = root.token_at_offset(mapped_range.start()).right_biased() else {
                continue;
            };
            let Some(expansion_elements) = token.find_expansion_elements(db, &cache) else {
                continue;
            };
            if expansion_elements.iter().any(|element| {
                element.parent().is_some_and(|parent| {
                    PsiNode::new(RsNode::from(parent)).is_enabled_by_cfg_with_crate(db, crate_)
                })
            }) {
                continue;
            }

            let color = RsColor::CfgDisabledCode;
            let mut ann = Annotation::new(
                mapped_range,
                RsCfgDisabledCodeAnnotator::CONDITIONALLY_DISABLED_CODE_SEVERITY,
                Some(RsBundle::message("text.conditionally.disabled.code", &[])),
            );
            ann.text_attributes = Some(color);
            self.results.push(ann);
        }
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

/// The macro call or the attribute macro call of an item `node` is, if its body intersects
/// `restricted_range`.
fn macro_call_intersecting(
    db: &RoverDb,
    node: &SyntaxNode,
    restricted_range: TextRange,
) -> Option<AnyRsPossibleMacroCall> {
    let kind = node.kind();
    if kind == SyntaxKind::MACRO_CALL.raw() {
        let call = PsiNode::new(RsNode::from(node.clone())).cast::<RsMacroCall>()?;
        let argument_range = call.syntax_node(db).macro_argument()?.syntax().text_range();
        if !argument_range.intersects(restricted_range) {
            return None;
        }
    } else if AnyRsAttrProcMacroOwner::can_cast(kind) {
        if !node.text_range().intersects(restricted_range) {
            return None;
        }
    }
    nested_macro_call(db, node)
}

/// The macro call `node` is, or the attribute macro call of the item `node`.
fn nested_macro_call(db: &RoverDb, node: &SyntaxNode) -> Option<AnyRsPossibleMacroCall> {
    let psi = PsiNode::new(RsNode::from(node.clone()));
    if let Some(call) = psi.cast::<RsMacroCall>() {
        return Some(AnyRsPossibleMacroCall::MacroCall(call));
    }
    let owner = AnyRsAttrProcMacroOwner::from_psi_node(psi)?;
    let attr = owner.proc_macro_attribute(db)?.attr()?.clone();
    Some(AnyRsPossibleMacroCall::MetaItem(attr))
}

/// A quick fix shared by the annotations of all the ranges its annotation is mapped to.
struct SharedFix(Arc<dyn LocalQuickFix>);

impl LocalQuickFix for SharedFix {
    fn name(&self) -> String {
        self.0.name()
    }

    fn family_name(&self) -> String {
        self.0.family_name()
    }

    fn apply(&self, ctx: &mut ActionContext<'_>) {
        self.0.apply(ctx);
    }

    fn starts_in_write_action(&self) -> bool {
        self.0.starts_in_write_action()
    }

    fn available_in_batch_mode(&self) -> bool {
        self.0.available_in_batch_mode()
    }

    fn supports_macros(&self) -> bool {
        self.0.supports_macros()
    }
}
