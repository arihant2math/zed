//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/lints/RsUnknownCrateTypesInspection.kt

use std::sync::{Arc, LazyLock};

use rover_base::bundle::RsBundle;
use rover_core::lang_core::rs_psi_pattern::RsPsiPattern;
use rover_core::psi::element::{PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::RsLitExprExt as _;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsExpr, RsLitExpr};
use rover_syntax::pattern::PsiPattern;
use rover_syntax::red::SyntaxElement;

use crate::fixes::name_suggestion_fix::NameSuggestionFix;
use crate::framework::action::LocalQuickFix;
use crate::framework::annotator::{HighlightSeverity, RsProblemsHolder};
use crate::inspections::RsLocalInspectionTool;
use crate::inspections::lints::rs_lint::RsLint;
use crate::inspections::lints::rs_lint_highlighting_type::RsLintHighlightingType;
use crate::inspections::lints::rs_lint_inspection::{RsLintInspection, node_of};

static INSIDE_CRATE_TYPE_ATTR_VALUE: LazyLock<PsiPattern> =
    LazyLock::new(RsPsiPattern::inside_crate_type_attr_value);

/// Reports unknown values of `#![crate_type = ".."]` (`unknown_crate_types`).
#[derive(Debug, Default, Clone, Copy)]
pub struct RsUnknownCrateTypesInspection;

impl RsUnknownCrateTypesInspection {
    pub const KNOWN_CRATE_TYPES: &'static [&'static str] = &[
        "bin",
        "lib",
        "dylib",
        "staticlib",
        "cdylib",
        "rlib",
        "proc-macro",
    ];

    fn visit_lit_expr(
        &self,
        db: &RoverDb,
        element: &PsiNode<RsLitExpr>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        if !INSIDE_CRATE_TYPE_ATTR_VALUE.accepts(&SyntaxElement::Node(element.syntax(db))) {
            return;
        }

        let Some(element_value) = element.string_value(db) else {
            return;
        };
        if Self::KNOWN_CRATE_TYPES.contains(&element_value.as_str()) {
            return;
        }

        let known_crate_types: Vec<String> = Self::KNOWN_CRATE_TYPES
            .iter()
            .map(|&crate_type| crate_type.to_owned())
            .collect();
        let expr = PsiNode::new(RsExpr::LitExpr(element.syntax_node(db)));
        let fixes = NameSuggestionFix::create_applicable(
            &expr,
            &element_value,
            &known_crate_types,
            1,
            Arc::new(|name| RsPsiFactory::new().create_expression(&format!("\"{name}\""))),
        )
        .into_iter()
        .map(|fix| Box::new(fix) as Box<dyn LocalQuickFix>)
        .collect();

        self.register_lint_problem(
            db,
            holder,
            element,
            RsBundle::message("inspection.message.invalid.crate.type.value", &[]),
            RsLintHighlightingType::DEFAULT,
            fixes,
        );
    }
}

impl RsLocalInspectionTool for RsUnknownCrateTypesInspection {
    fn short_name(&self) -> &'static str {
        "RsUnknownCrateTypes"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.unknown.crate.types.display.name", &[])
    }

    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::Error
    }

    fn is_syntax_only(&self) -> bool {
        true
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        if let Some(lit_expr) = node_of::<RsLitExpr>(element) {
            self.visit_lit_expr(db, &lit_expr, holder);
        }
    }
}

impl RsLintInspection for RsUnknownCrateTypesInspection {
    fn get_lint(&self, _element: &PsiNode<RsNode>) -> Option<RsLint> {
        Some(RsLint::UnknownCrateTypes)
    }
}
