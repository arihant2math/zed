//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/lints/RsNonShorthandFieldPatternsInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode as _;
use rover_syntax::generated::nodes::RsPatFieldFull;
use rover_syntax::red::SyntaxElement;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::framework::action::{ActionContext, LocalQuickFix};
use crate::framework::annotator::{HighlightSeverity, RsProblemsHolder};
use crate::inspections::RsLocalInspectionTool;
use crate::inspections::lints::rs_lint::RsLint;
use crate::inspections::lints::rs_lint_highlighting_type::RsLintHighlightingType;
use crate::inspections::lints::rs_lint_inspection::{RsLintInspection, node_of};

/// Reports field patterns `x: x` that can be written as `x` (`non_shorthand_field_patterns`).
#[derive(Debug, Default, Clone, Copy)]
pub struct RsNonShorthandFieldPatternsInspection;

impl RsNonShorthandFieldPatternsInspection {
    fn visit_pat_field_full(
        &self,
        db: &RoverDb,
        o: &PsiNode<RsPatFieldFull>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        let node = o.syntax_node(db);
        let Some(identifier) = node
            .identifier()
            .map(|identifier| identifier.text().to_owned())
        else {
            return;
        };
        let Some(binding) = node.pat().map(|pat| pat.syntax().text().to_string()) else {
            return;
        };
        if identifier != binding {
            return;
        }

        self.register_lint_problem(
            db,
            holder,
            o,
            RsBundle::message(
                "inspection.message.in.this.pattern.redundant",
                &[&identifier],
            ),
            RsLintHighlightingType::WEAK_WARNING,
            vec![Box::new(UseShorthandFieldPatternFix {
                element: o.clone(),
                identifier,
            })],
        );
    }
}

impl RsLocalInspectionTool for RsNonShorthandFieldPatternsInspection {
    fn short_name(&self) -> &'static str {
        "RsNonShorthandFieldPatterns"
    }

    fn display_name(&self) -> String {
        RsBundle::message(
            "inspection.rs.non.shorthand.field.patterns.display.name",
            &[],
        )
    }

    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::WeakWarning
    }

    fn is_syntax_only(&self) -> bool {
        true
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        if let Some(pat_field) = node_of::<RsPatFieldFull>(element) {
            self.visit_pat_field_full(db, &pat_field, holder);
        }
    }
}

impl RsLintInspection for RsNonShorthandFieldPatternsInspection {
    fn get_lint(&self, _element: &PsiNode<RsNode>) -> Option<RsLint> {
        Some(RsLint::NonShorthandFieldPatterns)
    }
}

/// Replaces the field pattern `x: x` with `x`.
struct UseShorthandFieldPatternFix {
    element: PsiNode<RsPatFieldFull>,
    identifier: String,
}

impl LocalQuickFix for UseShorthandFieldPatternFix {
    fn name(&self) -> String {
        RsBundle::message(
            "intention.name.use.shorthand.field.pattern",
            &[&self.identifier],
        )
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.use.shorthand.field.pattern", &[])
    }

    fn apply(&self, ctx: &mut ActionContext<'_>) {
        let db = ctx.db;
        let Some(node) = self.element.try_syntax_node(db) else {
            return;
        };
        let Some(pat) = node.pat() else {
            return;
        };
        let pat_binding =
            RsPsiFactory::new().create_pat_binding(&pat.syntax().text().to_string(), false, false);
        let mut editor = SyntaxEditor::new(node.syntax().clone());
        editor.replace(node.syntax().clone(), pat_binding.syntax().clone());
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot use the shorthand field pattern: {error}");
        }
    }

    fn supports_macros(&self) -> bool {
        true
    }
}
