//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/lints/RsUnreachableCodeInspection.kt

use rover_base::bundle::RsBundle;
use rover_base::text::{TextRange, TextSize};
use rover_core::injected::rs_doctest_language_injector::RsDoctestLanguageInjectorRsElementExt as _;
use rover_core::psi::element::{
    AnyRsInferenceContextOwner, FromPsiNode as _, PsiElement, PsiNode, RsNode,
};
use rover_core::psi::ext::PsiElementExt as _;
use rover_core::psi::rs_code_fragment::RsCodeFragment;
use rover_core::types::extensions::ExtensionsRsInferenceContextOwnerExt as _;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsFunction;
use rover_syntax::red::{SyntaxElement, TreeOrigin};

use crate::fixes::substitute_text_fix::SubstituteTextFix;
use crate::framework::action::LocalQuickFix;
use crate::framework::annotator::RsProblemsHolder;
use crate::inspections::RsLocalInspectionTool;
use crate::inspections::lints::rs_lint::RsLint;
use crate::inspections::lints::rs_lint_highlighting_type::RsLintHighlightingType;
use crate::inspections::lints::rs_lint_inspection::{RsLintInspection, node_of};

/// Reports code that is never executed according to the control flow graph of a function
/// (`unreachable_code`).
#[derive(Debug, Default, Clone, Copy)]
pub struct RsUnreachableCodeInspection;

impl RsUnreachableCodeInspection {
    fn visit_function(
        &self,
        db: &RoverDb,
        func: &PsiNode<RsFunction>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        if func.is_doctest_injection(db) {
            return;
        }
        let Some(owner) = AnyRsInferenceContextOwner::from_psi_node(func.psi()) else {
            return;
        };
        let Some(control_flow_graph) = owner.control_flow_graph(db) else {
            return;
        };
        if control_flow_graph.unreachable_elements.is_empty() {
            return;
        }

        // Collect text ranges of unreachable elements and merge them in order to highlight
        // most enclosing ranges entirely, instead of highlighting each element separately
        let mut sorted_ranges: Vec<TextRange> = control_flow_graph
            .unreachable_elements
            .iter()
            .filter(|element| is_physical(db, *element))
            .map(|element| element.range_with_prev_space(db))
            .collect();
        sorted_ranges.sort_by_key(|range| (range.start(), range.end()));

        for range in merge_ranges(&sorted_ranges) {
            self.register_unreachable_problem(db, holder, func, range);
        }
    }

    fn register_unreachable_problem(
        &self,
        db: &RoverDb,
        holder: &mut RsProblemsHolder<'_>,
        func: &PsiNode<RsFunction>,
        range: TextRange,
    ) {
        let Some(file) = func.containing_file(db) else {
            return;
        };
        let text = func.syntax(db).root().text();
        let Some(stripped_range) = strip_whitespace(&text, range)
            .and_then(|range| range.checked_sub(func.text_range().start()))
        else {
            return;
        };
        let fixes = SubstituteTextFix::delete(
            db,
            RsBundle::message("intention.name.remove.unreachable.code", &[]),
            &file,
            range,
        )
        .into_iter()
        .map(|fix| Box::new(fix) as Box<dyn LocalQuickFix>)
        .collect();
        self.register_lint_problem_with_range_in_element(
            db,
            holder,
            func,
            RsBundle::message("inspection.message.unreachable.code", &[]),
            stripped_range,
            RsLintHighlightingType::UNUSED_SYMBOL,
            fixes,
        );
    }
}

impl RsLocalInspectionTool for RsUnreachableCodeInspection {
    fn short_name(&self) -> &'static str {
        "RsUnreachableCode"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.message.unreachable.code", &[])
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        if let Some(func) = node_of::<RsFunction>(element) {
            self.visit_function(db, &func, holder);
        }
    }
}

impl RsLintInspection for RsUnreachableCodeInspection {
    fn get_lint(&self, _element: &PsiNode<RsNode>) -> Option<RsLint> {
        Some(RsLint::UnreachableCode)
    }
}

/// Merges intersecting (including adjacent) text ranges, sorted by start and then by end
/// offset, into one.
fn merge_ranges(sorted_ranges: &[TextRange]) -> Vec<TextRange> {
    let mut merged: Vec<TextRange> = Vec::new();
    for &range in sorted_ranges {
        match merged.last_mut() {
            Some(left_neighbour) if left_neighbour.intersects(range) => {
                *left_neighbour = left_neighbour.cover(range);
            }
            _ => merged.push(range),
        }
    }
    merged
}

/// Whether `element` belongs to a real tree rather than to an in-memory copy.
fn is_physical(db: &RoverDb, element: &impl PsiElement) -> bool {
    if element.tree_id().is_physical() {
        return true;
    }
    let Some(root) = element.psi().try_syntax(db).map(|node| node.root()) else {
        return true;
    };
    match root.origin() {
        TreeOrigin::Physical(_)
        | TreeOrigin::MacroExpansion { .. }
        | TreeOrigin::Doctest { .. } => true,
        TreeOrigin::CodeFragment { .. } => {
            RsCodeFragment::from_root(&root).is_none_or(|fragment| fragment.is_physical())
        }
        TreeOrigin::Synthetic { .. } => false,
    }
}

/// `range` without the whitespace at its ends; `None` if it does not lie inside `text`.
fn strip_whitespace(text: &str, range: TextRange) -> Option<TextRange> {
    let slice = text.get(usize::from(range.start())..usize::from(range.end()))?;
    let without_start = slice.trim_start();
    let start = range.start() + TextSize::of(&slice[..slice.len() - without_start.len()]);
    let stripped = without_start.trim_end();
    Some(TextRange::at(start, TextSize::of(stripped)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn range(start: u32, end: u32) -> TextRange {
        TextRange::new(start.into(), end.into())
    }

    #[test]
    fn merges_intersecting_and_adjacent_ranges() {
        let ranges = [
            range(0, 3),
            range(3, 5),
            range(4, 9),
            range(11, 12),
            range(12, 14),
        ];
        assert_eq!(merge_ranges(&ranges), [range(0, 9), range(11, 14)]);
        assert_eq!(merge_ranges(&[]), []);
    }

    #[test]
    fn strips_whitespace_from_both_ends() {
        let text = "fn f() {\n    a;\n    b;\n}";
        assert_eq!(strip_whitespace(text, range(8, 15)), Some(range(13, 15)));
        assert_eq!(strip_whitespace(text, range(8, 9)), Some(range(9, 9)));
        assert_eq!(strip_whitespace(text, range(8, 100)), None);
    }
}
