pub mod annotation_session_ex;
pub use self::annotation_session_ex::*;
pub mod annotator_base;
pub use self::annotator_base::*;
pub mod format;
pub mod rs_annotation_holder;
pub use self::rs_annotation_holder::*;
pub mod rs_attr_error_annotator;
pub use self::rs_attr_error_annotator::*;
pub mod rs_attr_highlighting_annotator;
pub use self::rs_attr_highlighting_annotator::*;
pub mod rs_cfg_disabled_code_annotator;
pub use self::rs_cfg_disabled_code_annotator::*;
pub mod rs_doc_highlighting_annotator;
pub use self::rs_doc_highlighting_annotator::*;
pub mod rs_doctest_annotator;
pub use self::rs_doctest_annotator::*;
pub mod rs_edition2018_keywords_annotator;
pub use self::rs_edition2018_keywords_annotator::*;
pub mod rs_error_annotator;
pub use self::rs_error_annotator::*;
pub mod rs_expression_annotator;
pub use self::rs_expression_annotator::*;
pub mod rs_external_linter_fixes;
pub use self::rs_external_linter_fixes::*;
pub mod rs_external_linter_pass;
pub use self::rs_external_linter_pass::*;
pub mod rs_external_linter_utils;
pub use self::rs_external_linter_utils::*;
pub mod rs_highlighting_annotator;
pub use self::rs_highlighting_annotator::*;
pub mod rs_highlighting_mutable_annotator;
pub use self::rs_highlighting_mutable_annotator::*;
pub mod rs_highlighting_pass_factory_registrar;
pub use self::rs_highlighting_pass_factory_registrar::*;
pub mod rs_literal_annotator;
pub use self::rs_literal_annotator::*;
pub mod rs_macro_expansion_highlighting_pass;
pub use self::rs_macro_expansion_highlighting_pass::*;
pub mod rs_syntax_errors_annotator;
pub use self::rs_syntax_errors_annotator::*;
pub mod rs_unsafe_expression_annotator;
pub use self::rs_unsafe_expression_annotator::*;

use rover_base::bundle::RsBundle;
use rover_base::cancel::check_canceled_current;
use rover_base::colors::RsColor;
use rover_base::ids::FileId;
use rover_base::text::TextRange;
use rover_core::crate_::{CrateExt, CrateRef};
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

use self::format::RsFormatMacroAnnotator;
use crate::framework::annotator::{
    Annotation, AnnotationHolder, AnnotationSession, Annotator, HighlightSeverity,
};

/// The annotators of Rust files with their class names, in the registration order of
/// `rust-core.xml`.
pub static ALL_ANNOTATORS: &[(&str, &dyn Annotator)] = &[
    (RsDoctestAnnotator::NAME, &RsDoctestAnnotator),
    (RsAttrErrorAnnotator::NAME, &RsAttrErrorAnnotator),
    (
        RsDocHighlightingAnnotator::NAME,
        &RsDocHighlightingAnnotator,
    ),
    (RsSyntaxErrorsAnnotator::NAME, &RsSyntaxErrorsAnnotator),
    (
        RsEdition2018KeywordsAnnotator::NAME,
        &RsEdition2018KeywordsAnnotator,
    ),
    (RsLiteralAnnotator::NAME, &RsLiteralAnnotator),
    (RsFormatMacroAnnotator::NAME, &RsFormatMacroAnnotator),
    (
        RsAttrHighlightingAnnotator::NAME,
        &RsAttrHighlightingAnnotator,
    ),
    (RsHighlightingAnnotator::NAME, &RsHighlightingAnnotator),
    (
        RsHighlightingMutableAnnotator::NAME,
        &RsHighlightingMutableAnnotator,
    ),
    (RsExpressionAnnotator::NAME, &RsExpressionAnnotator),
    (RsErrorAnnotator::NAME, &RsErrorAnnotator),
    (
        RsUnsafeExpressionAnnotator::NAME,
        &RsUnsafeExpressionAnnotator,
    ),
    (
        RsCfgDisabledCodeAnnotator::NAME,
        &RsCfgDisabledCodeAnnotator,
    ),
];

/// The annotators of [`ALL_ANNOTATORS`] that can report problems, in the same order. The others
/// only color code with silent annotations of `Information` severity, which are neither
/// diagnostics nor hide the warnings of other annotators.
pub static DIAGNOSTIC_ANNOTATORS: &[(&str, &dyn Annotator)] = &[
    (RsAttrErrorAnnotator::NAME, &RsAttrErrorAnnotator),
    (RsSyntaxErrorsAnnotator::NAME, &RsSyntaxErrorsAnnotator),
    (
        RsEdition2018KeywordsAnnotator::NAME,
        &RsEdition2018KeywordsAnnotator,
    ),
    (RsLiteralAnnotator::NAME, &RsLiteralAnnotator),
    (RsFormatMacroAnnotator::NAME, &RsFormatMacroAnnotator),
    (RsExpressionAnnotator::NAME, &RsExpressionAnnotator),
    (RsErrorAnnotator::NAME, &RsErrorAnnotator),
    (
        RsUnsafeExpressionAnnotator::NAME,
        &RsUnsafeExpressionAnnotator,
    ),
    (
        RsCfgDisabledCodeAnnotator::NAME,
        &RsCfgDisabledCodeAnnotator,
    ),
];

/// The annotators [`RsMacroExpansionHighlightingPass`] runs on the expansions of declarative
/// macros that can report problems, in the same order.
static DIAGNOSTIC_ANNOTATORS_FOR_DECL_MACROS: &[&dyn Annotator] =
    &[&RsEdition2018KeywordsAnnotator, &RsFormatMacroAnnotator];

/// The annotators [`RsMacroExpansionHighlightingPass`] runs on the expansions of attribute
/// macros that can report problems, in the same order.
static DIAGNOSTIC_ANNOTATORS_FOR_ATTR_MACROS: &[&dyn Annotator] = &[
    &RsEdition2018KeywordsAnnotator,
    &RsFormatMacroAnnotator,
    &RsErrorAnnotator,
    &RsUnsafeExpressionAnnotator,
];

/// The problems [`RsMacroExpansionHighlightingPass`] finds in the bodies of the macro calls of
/// `item`, a child of `root`, the tree of `file_id`, without fixes: the annotations of the pass
/// restricted to the range of `item` that have a message or are errors, in the same order.
/// Only the macro calls of `item` are visited, and only the annotators that can report
/// problems run on their expansions.
pub fn macro_expansion_problems(
    db: &RoverDb,
    file_id: FileId,
    root: &SyntaxNode,
    item: &SyntaxNode,
) -> Vec<Annotation> {
    let range = item.text_range();
    let mut macros: Vec<MacroCallPreparedForHighlighting> = item
        .descendants()
        .filter_map(|node| macro_call_intersecting(db, &node, range))
        .filter_map(|call| call.prepare_for_expansion_highlighting(db, None))
        .collect();
    if macros.is_empty() {
        return Vec::new();
    }
    let Some(file) = RsFile::from_file_id(db, file_id) else {
        return Vec::new();
    };
    let crate_ = AnyRsElement::from(file.into_psi_node())
        .containing_crate(db)
        .as_not_fake();
    let mut problems = Vec::new();
    while let Some(macro_) = macros.pop() {
        let mut session = AnnotationSession::new(file_id);
        session.tree_id = macro_.expansion.file.psi_node().syntax(db).tree_id();
        session.set_current_crate(crate_.clone());
        let mut holder = AnnotationHolder::new(session);
        let annotators = if macro_.is_deeply_attr_macro {
            DIAGNOSTIC_ANNOTATORS_FOR_ATTR_MACROS
        } else {
            DIAGNOSTIC_ANNOTATORS_FOR_DECL_MACROS
        };
        let mut cfg_disabled_elements = Vec::new();
        for element in macro_.elements_for_highlighting(db) {
            if RsCfgDisabledCodeAnnotator::should_highlight_as_cfs_disabled(db, &element, &holder) {
                cfg_disabled_elements.push(element.clone());
            }
            holder.set_current_element(element.text_range());
            for annotator in annotators {
                check_canceled_current();
                annotator.annotate(db, &element, &mut holder);
            }
            if let SyntaxElement::Node(node) = &element
                && let Some(call) = nested_macro_call(db, node)
            {
                macros.extend(call.prepare_for_expansion_highlighting(db, Some(&macro_)));
            }
        }
        for annotation in holder.into_annotations() {
            if annotation.message.is_none() && annotation.severity != HighlightSeverity::Error {
                continue;
            }
            for mapped in map_range_from_expansion_to_call_body(
                db,
                &macro_.expansion,
                &macro_.macro_call,
                annotation.range,
            ) {
                let mut problem =
                    Annotation::new(mapped, annotation.severity, annotation.message.clone());
                problem.tooltip = annotation.tooltip.clone();
                problem.highlight_kind = annotation.highlight_kind;
                problem.text_attributes = annotation.text_attributes;
                problem.error_code = annotation.error_code.clone();
                problem.after_end_of_line = annotation.after_end_of_line;
                problem.needs_update_on_typing = annotation.needs_update_on_typing;
                problems.push(problem);
            }
        }
        if let Some(crate_) = &crate_
            && RsCfgDisabledCodeAnnotator::is_enabled(db)
        {
            problems.extend(cfg_disabled_ranges(
                db,
                root,
                crate_,
                &macro_,
                &cfg_disabled_elements,
            ));
        }
    }
    problems.retain(|problem| range.contains_range(problem.range));
    problems
}

/// The ranges of the call body of `macro_` mapped from `cfg_disabled_elements` whose expansion
/// elements are all disabled by `cfg`, highlighted as conditionally disabled code.
fn cfg_disabled_ranges(
    db: &RoverDb,
    root: &SyntaxNode,
    crate_: &CrateRef,
    macro_: &MacroCallPreparedForHighlighting,
    cfg_disabled_elements: &[SyntaxElement],
) -> Vec<Annotation> {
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
    mapped_ranges
        .into_iter()
        .filter(|range| {
            let Some(token) = root.token_at_offset(range.start()).right_biased() else {
                return false;
            };
            let Some(expansion_elements) = token.find_expansion_elements(db, &cache) else {
                return false;
            };
            !expansion_elements.iter().any(|element| {
                element.parent().is_some_and(|parent| {
                    PsiNode::new(RsNode::from(parent)).is_enabled_by_cfg_with_crate(db, crate_)
                })
            })
        })
        .map(|range| {
            let mut annotation = Annotation::new(
                range,
                RsCfgDisabledCodeAnnotator::CONDITIONALLY_DISABLED_CODE_SEVERITY,
                Some(RsBundle::message("text.conditionally.disabled.code", &[])),
            );
            annotation.text_attributes = Some(RsColor::CfgDisabledCode);
            annotation
        })
        .collect()
}

/// The macro call or the attribute macro call of an item `node` is, if its body intersects
/// `range`.
fn macro_call_intersecting(
    db: &RoverDb,
    node: &SyntaxNode,
    range: TextRange,
) -> Option<AnyRsPossibleMacroCall> {
    let kind = node.kind();
    if kind == SyntaxKind::MACRO_CALL.raw() {
        let call = PsiNode::new(RsNode::from(node.clone())).cast::<RsMacroCall>()?;
        let argument_range = call.syntax_node(db).macro_argument()?.syntax().text_range();
        if !argument_range.intersects(range) {
            return None;
        }
    } else if AnyRsAttrProcMacroOwner::can_cast(kind) && !node.text_range().intersects(range) {
        return None;
    }
    nested_macro_call(db, node)
}

/// Whether an attribute macro expands the item `node`.
pub fn is_attribute_macro_call(db: &RoverDb, node: &SyntaxNode) -> bool {
    AnyRsAttrProcMacroOwner::can_cast(node.kind())
        && matches!(
            nested_macro_call(db, node),
            Some(AnyRsPossibleMacroCall::MetaItem(_))
        )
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
