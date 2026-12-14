//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/annotator/RsMacroExpansionHighlightingPass.kt

use std::cell::OnceCell;
use std::sync::Arc;

use rover_base::bundle::RsBundle;
use rover_base::cancel::check_canceled_current;
use rover_base::colors::RsColor;
use rover_base::ids::FileId;
use rover_base::text::TextRange;
use rover_core::crate_::{CrateExt, CrateRef};
use rover_core::macros::macro_expansion::MacroExpansionRsPossibleMacroCallExt;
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
use rover_db::{CacheKey, CacheNs, Deps, Relocate, RoverDb, TreeRelocation};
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
use crate::framework::action::LocalQuickFix;
use crate::framework::annotator::{
    Annotation, AnnotationHolder, AnnotationSession, Annotator, HighlightSeverity, SharedFix,
};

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

    pub fn do_collect_information(&mut self, db: &RoverDb) {
        let Some(file) = RsFile::from_file_id(db, self.file_id) else {
            return;
        };
        let root = file.syntax_node(db).syntax().clone();
        let macros = prepared_macro_calls(db, &root, self.restricted_range);
        if macros.is_empty() {
            return;
        }
        MacroHighlighter::new(db, self.file_id, root, AnnotatorSet::All).highlight(macros, &mut self.results);
    }

    /// The colors the pass gives to the bodies of the macro calls intersecting
    /// `restricted_range` in `root`, the tree of `file_id`, in the order of
    /// [`RsMacroExpansionHighlightingPass::do_collect_information`].
    ///
    /// Only the annotators that can color code run. The colors of the macro calls of every child
    /// of the root inside `restricted_range` are cached until the Rust structure or the Cargo
    /// project changes or an edit touches the child.
    pub fn highlighting_colors(
        db: &RoverDb,
        file_id: FileId,
        root: &SyntaxNode,
        restricted_range: TextRange,
    ) -> Vec<(TextRange, RsColor)> {
        let highlighter = MacroHighlighter::new(db, file_id, root.clone(), AnnotatorSet::Colors);
        let mut colors = Vec::new();
        // The macro calls are highlighted from the last one in preorder
        for child in root.children().collect::<Vec<_>>().into_iter().rev() {
            let range = child.text_range();
            if restricted_range.contains_range(range) {
                let key = CacheKey::new(MACRO_CALL_COLORS, child.node_key());
                let child_colors =
                    db.cached_relocatable(key, Deps::RUST_STRUCTURE | Deps::CARGO, || {
                        let mut child_colors = Vec::new();
                        let macros = prepared_macro_calls(db, &child, range);
                        highlighter.highlight(macros, &mut child_colors);
                        MacroCallColors(child_colors.into())
                    });
                colors.extend_from_slice(&child_colors.0);
            } else if range.intersects(restricted_range) {
                let macros = prepared_macro_calls(db, &child, restricted_range);
                highlighter.highlight(macros, &mut colors);
            }
        }
        let root_macro = macro_call_intersecting(db, root, restricted_range)
            .and_then(|call| call.prepare_for_expansion_highlighting(db, None));
        highlighter.highlight(root_macro.into_iter().collect(), &mut colors);
        colors
    }
}

const MACRO_CALL_COLORS: CacheNs = CacheNs::new("org.rust.ide.annotator.MACRO_CALL_COLORS");

/// The colors of the macro call bodies of a child of the root of a file.
#[derive(Clone)]
struct MacroCallColors(Arc<[(TextRange, RsColor)]>);

impl Relocate for MacroCallColors {
    fn relocate(&self, relocation: &TreeRelocation) -> Option<MacroCallColors> {
        self.0
            .iter()
            .map(|&(range, color)| Some((relocation.relocate_text_range(range)?, color)))
            .collect::<Option<Arc<[_]>>>()
            .map(MacroCallColors)
    }
}

/// The annotators run on the expansions of declarative macros.
static ANNOTATORS_FOR_DECL_MACROS: &[&dyn Annotator] = &[
    &RsEdition2018KeywordsAnnotator,
    &RsAttrHighlightingAnnotator,
    &RsHighlightingMutableAnnotator,
    &RsFormatMacroAnnotator,
];

/// The annotators run on the expansions of attribute macros.
static ANNOTATORS_FOR_ATTR_MACROS: &[&dyn Annotator] = &[
    &RsEdition2018KeywordsAnnotator,
    &RsAttrHighlightingAnnotator,
    &RsHighlightingMutableAnnotator,
    &RsFormatMacroAnnotator,
    &RsErrorAnnotator,
    &RsUnsafeExpressionAnnotator,
];

/// The annotators of [`ANNOTATORS_FOR_ATTR_MACROS`] that can color code: all but
/// [`RsErrorAnnotator`], whose annotations have no colors.
static COLOR_ANNOTATORS_FOR_ATTR_MACROS: &[&dyn Annotator] = &[
    &RsEdition2018KeywordsAnnotator,
    &RsAttrHighlightingAnnotator,
    &RsHighlightingMutableAnnotator,
    &RsFormatMacroAnnotator,
    &RsUnsafeExpressionAnnotator,
];

/// The annotators of [`ANNOTATORS_FOR_DECL_MACROS`] that can report problems.
static PROBLEM_ANNOTATORS_FOR_DECL_MACROS: &[&dyn Annotator] =
    &[&RsEdition2018KeywordsAnnotator, &RsFormatMacroAnnotator];

/// The annotators of [`ANNOTATORS_FOR_ATTR_MACROS`] that can report problems.
static PROBLEM_ANNOTATORS_FOR_ATTR_MACROS: &[&dyn Annotator] = &[
    &RsEdition2018KeywordsAnnotator,
    &RsFormatMacroAnnotator,
    &RsErrorAnnotator,
    &RsUnsafeExpressionAnnotator,
];

/// The problems that the annotators of the expansion of the attribute macro call of `owner`, an
/// item of `root`, the tree of `file_id`, report in `member`, an item nested in `owner`, without
/// fixes, as `macro_expansion_problems` finds them for `owner`.
///
/// Only the part of the expansion expanded from `member` alone is annotated (with the macro
/// calls nested in it), so that a change of `member` does not check the whole expansion again.
pub fn attribute_macro_member_problems(
    db: &RoverDb,
    file_id: FileId,
    root: &SyntaxNode,
    owner: &SyntaxNode,
    member: &SyntaxNode,
) -> Vec<Annotation> {
    let Some(call @ AnyRsPossibleMacroCall::MetaItem(_)) = nested_macro_call(db, owner) else {
        return Vec::new();
    };
    let Some(macro_) = call.prepare_for_expansion_highlighting(db, None) else {
        return Vec::new();
    };
    let range = member.text_range();
    let elements = expanded_elements(db, &macro_, member);
    let mut problems = Problems(Vec::new());
    MacroHighlighter::new(db, file_id, root.clone(), AnnotatorSet::Problems)
        .highlight_parts(vec![(macro_, Some(elements))], &mut problems);
    let mut problems = problems.0;
    problems.retain(|problem| range.contains_range(problem.range));
    problems
}

/// The elements of the expansion of `macro_` expanded from `member`, a part of its call body:
/// the subtrees of the largest expansion nodes that map into `member` alone, children before
/// their parents.
fn expanded_elements(
    db: &RoverDb,
    macro_: &MacroCallPreparedForHighlighting,
    member: &SyntaxNode,
) -> Vec<SyntaxElement> {
    let range = member.text_range();
    let maps_into_member = |node: &SyntaxNode| {
        let mapped = map_range_from_expansion_to_call_body(
            db,
            &macro_.expansion,
            &macro_.macro_call,
            node.text_range(),
        );
        !mapped.is_empty() && mapped.iter().all(|it| range.contains_range(*it))
    };
    let Some(tokens) = member
        .descendants_with_tokens()
        .filter_map(|element| element.into_token())
        .filter(|token| !SyntaxKind::from_raw(token.kind()).is_some_and(SyntaxKind::is_trivia))
        .find_map(|token| token.find_expansion_elements(db, &AttrCache::NoCache))
    else {
        return Vec::new();
    };
    let mut seen = FxHashSet::default();
    let mut elements = Vec::new();
    for token in tokens {
        let Some(expanded) = token
            .parent_ancestors()
            .take_while(|node| maps_into_member(node))
            .last()
        else {
            continue;
        };
        if !seen.insert(expanded.text_range()) {
            continue;
        }
        collect_post_order(&expanded, &mut elements);
        elements.push(SyntaxElement::Node(expanded));
    }
    elements
}

/// Collects the descendants of `node`, children before their parents.
fn collect_post_order(node: &SyntaxNode, elements: &mut Vec<SyntaxElement>) {
    for child in node.children_with_tokens() {
        if let SyntaxElement::Node(child) = &child {
            collect_post_order(child, elements);
        }
        elements.push(child);
    }
}

/// The macro calls of the subtree of `node` intersecting `restricted_range` that can be
/// highlighted, in preorder.
fn prepared_macro_calls(
    db: &RoverDb,
    node: &SyntaxNode,
    restricted_range: TextRange,
) -> Vec<MacroCallPreparedForHighlighting> {
    node.descendants()
        .filter_map(|node| macro_call_intersecting(db, &node, restricted_range))
        .filter_map(|call| call.prepare_for_expansion_highlighting(db, None))
        .collect()
}

/// Where the annotations of the expansions go once mapped to the call bodies.
trait HighlightSink {
    /// Adds `ann`, an annotation of the expansion of `macro_`.
    fn add_expansion_annotation(
        &mut self,
        db: &RoverDb,
        macro_: &MacroCallPreparedForHighlighting,
        ann: Annotation,
    );

    /// Adds the conditionally disabled code at `range` of a call body.
    fn add_cfg_disabled_code(&mut self, range: TextRange);
}

impl HighlightSink for Vec<Annotation> {
    /// Adds `ann` at each range of the call body it maps to, keeping the quick fixes that
    /// support macros.
    fn add_expansion_annotation(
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
            self.push(new_ann);
        }
    }

    fn add_cfg_disabled_code(&mut self, range: TextRange) {
        let mut ann = Annotation::new(
            range,
            RsCfgDisabledCodeAnnotator::CONDITIONALLY_DISABLED_CODE_SEVERITY,
            Some(RsBundle::message("text.conditionally.disabled.code", &[])),
        );
        ann.text_attributes = Some(RsColor::CfgDisabledCode);
        self.push(ann);
    }
}

/// The annotations that are problems, i.e. that have a message or are errors, mapped to the
/// call bodies without their quick fixes.
struct Problems(Vec<Annotation>);

impl HighlightSink for Problems {
    fn add_expansion_annotation(
        &mut self,
        db: &RoverDb,
        macro_: &MacroCallPreparedForHighlighting,
        ann: Annotation,
    ) {
        if ann.message.is_none() && ann.severity != HighlightSeverity::Error {
            return;
        }
        for mapped_range in map_range_from_expansion_to_call_body(
            db,
            &macro_.expansion,
            &macro_.macro_call,
            ann.range,
        ) {
            self.0.push(copy_with_range(&ann, mapped_range));
        }
    }

    fn add_cfg_disabled_code(&mut self, range: TextRange) {
        self.0.add_cfg_disabled_code(range);
    }
}

impl HighlightSink for Vec<(TextRange, RsColor)> {
    fn add_expansion_annotation(
        &mut self,
        db: &RoverDb,
        macro_: &MacroCallPreparedForHighlighting,
        ann: Annotation,
    ) {
        let Some(color) = ann.text_attributes else {
            return;
        };
        for mapped_range in map_range_from_expansion_to_call_body(
            db,
            &macro_.expansion,
            &macro_.macro_call,
            ann.range,
        ) {
            self.push((mapped_range, color));
        }
    }

    fn add_cfg_disabled_code(&mut self, range: TextRange) {
        self.push((range, RsColor::CfgDisabledCode));
    }
}

/// Which annotators [`MacroHighlighter`] runs on the expansions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AnnotatorSet {
    All,
    /// Only those that can color code.
    Colors,
    /// Only those that can report problems.
    Problems,
}

/// Runs the annotators on the expansions of the macro calls of a file.
struct MacroHighlighter<'a> {
    db: &'a RoverDb,
    file_id: FileId,
    root: SyntaxNode,
    annotators: AnnotatorSet,
    /// The crate of the file, and the cache of the attribute macros of its elements.
    crate_: OnceCell<(Option<CrateRef>, AttrCache)>,
}

impl<'a> MacroHighlighter<'a> {
    fn new(
        db: &'a RoverDb,
        file_id: FileId,
        root: SyntaxNode,
        annotators: AnnotatorSet,
    ) -> MacroHighlighter<'a> {
        MacroHighlighter {
            db,
            file_id,
            root,
            annotators,
            crate_: OnceCell::new(),
        }
    }

    fn crate_and_attr_cache(&self) -> &(Option<CrateRef>, AttrCache) {
        self.crate_.get_or_init(|| {
            let crate_ = RsFile::from_file_id(self.db, self.file_id).and_then(|file| {
                AnyRsElement::from(file.into_psi_node())
                    .containing_crate(self.db)
                    .as_not_fake()
            });
            let cache = AttrCache::HashMapCache(HashMapCache::new(crate_.clone()));
            (crate_, cache)
        })
    }

    /// Highlights `macros` and the macro calls nested in their expansions, from the last one.
    fn highlight(
        &self,
        macros: Vec<MacroCallPreparedForHighlighting>,
        sink: &mut impl HighlightSink,
    ) {
        let macros = macros.into_iter().map(|macro_| (macro_, None)).collect();
        self.highlight_parts(macros, sink);
    }

    /// Highlights the given elements of the expansions of `macros` (all if `None`) and the macro
    /// calls nested in them, from the last one.
    fn highlight_parts(
        &self,
        mut macros: Vec<(MacroCallPreparedForHighlighting, Option<Vec<SyntaxElement>>)>,
        sink: &mut impl HighlightSink,
    ) {
        if macros.is_empty() {
            return;
        }
        let db = self.db;
        let (crate_, attr_cache) = self.crate_and_attr_cache();
        let (annotators_for_decl_macros, annotators_for_attr_macros) = match self.annotators {
            AnnotatorSet::All => (ANNOTATORS_FOR_DECL_MACROS, ANNOTATORS_FOR_ATTR_MACROS),
            AnnotatorSet::Colors => (ANNOTATORS_FOR_DECL_MACROS, COLOR_ANNOTATORS_FOR_ATTR_MACROS),
            AnnotatorSet::Problems => (
                PROBLEM_ANNOTATORS_FOR_DECL_MACROS,
                PROBLEM_ANNOTATORS_FOR_ATTR_MACROS,
            ),
        };

        while let Some((macro_, elements)) = macros.pop() {
            let mut session = AnnotationSession::new(self.file_id);
            session.tree_id = macro_.expansion.file.psi_node().syntax(db).tree_id();
            session.set_current_crate(crate_.clone());
            let mut holder = AnnotationHolder::new(session);
            let annotators = if macro_.is_deeply_attr_macro {
                annotators_for_attr_macros
            } else {
                annotators_for_decl_macros
            };
            let mut cfg_disabled_elements = Vec::new();
            // The colors of an element are within its range, so the elements that are not
            // mapped from the call body would only get colors that are dropped
            let body_ranges = (self.annotators == AnnotatorSet::Colors)
                .then(|| BodyRangesInExpansion::new(db, &macro_));
            let elements = elements.unwrap_or_else(|| macro_.elements_for_highlighting(db));

            for element in elements {
                if body_ranges
                    .as_ref()
                    .is_some_and(|ranges| !ranges.intersects(element.text_range()))
                {
                    continue;
                }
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
                    macros.extend(
                        call.prepare_for_expansion_highlighting(db, Some(&macro_))
                            .map(|nested| (nested, None)),
                    );
                }
            }

            for ann in holder.into_annotations() {
                sink.add_expansion_annotation(db, &macro_, ann);
            }

            if let Some(crate_) = crate_
                && RsCfgDisabledCodeAnnotator::is_enabled(db)
            {
                for range in
                    self.cfg_disabled_ranges(crate_, attr_cache, &macro_, &cfg_disabled_elements)
                {
                    sink.add_cfg_disabled_code(range);
                }
            }
        }
    }

    /// The ranges of the call body mapped from `cfg_disabled_elements` whose expansion
    /// elements are all disabled by `cfg`.
    fn cfg_disabled_ranges(
        &self,
        crate_: &CrateRef,
        attr_cache: &AttrCache,
        macro_: &MacroCallPreparedForHighlighting,
        cfg_disabled_elements: &[SyntaxElement],
    ) -> Vec<TextRange> {
        let db = self.db;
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

        mapped_ranges.retain(|mapped_range| {
            let Some(token) = self
                .root
                .token_at_offset(mapped_range.start())
                .right_biased()
            else {
                return false;
            };
            let Some(expansion_elements) = token.find_expansion_elements(db, attr_cache) else {
                return false;
            };
            !expansion_elements.iter().any(|element| {
                element.parent().is_some_and(|parent| {
                    PsiNode::new(RsNode::from(parent)).is_enabled_by_cfg_with_crate(db, crate_)
                })
            })
        });
        mapped_ranges
    }
}

/// The ranges of an expansion its call body is mapped to, sorted and merged. An annotation of
/// the expansion maps to the call body only if it intersects one of them.
struct BodyRangesInExpansion(Vec<TextRange>);

impl BodyRangesInExpansion {
    fn new(db: &RoverDb, macro_: &MacroCallPreparedForHighlighting) -> BodyRangesInExpansion {
        let file_offset = macro_
            .macro_call
            .expansion_context(db)
            .expansion_file_start_offset();
        let mut ranges: Vec<TextRange> = macro_
            .expansion
            .ranges(db)
            .ranges()
            .iter()
            .map(|range| range.dst_range() + file_offset)
            .filter(|range| !range.is_empty())
            .collect();
        ranges.sort_unstable_by_key(|range| range.start());
        let mut merged: Vec<TextRange> = Vec::with_capacity(ranges.len());
        for range in ranges {
            match merged.last_mut() {
                Some(last) if range.start() <= last.end() => *last = last.cover(range),
                _ => merged.push(range),
            }
        }
        BodyRangesInExpansion(merged)
    }

    /// Whether `range` has a non-empty intersection with one of the ranges.
    fn intersects(&self, range: TextRange) -> bool {
        let index = self.0.partition_point(|it| it.end() <= range.start());
        self.0.get(index).is_some_and(|it| it.start() < range.end())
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
    } else if AnyRsAttrProcMacroOwner::can_cast(kind)
        && !node.text_range().intersects(restricted_range)
    {
        return None;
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
