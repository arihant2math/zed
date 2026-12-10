//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsAttrWithoutParenthesesInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::{RsMetaItemExt, RsMetaItemRsMetaItemPsiOrStubExt};
use rover_core::utils::rs_diagnostic::{RsDiagnostic, RsDiagnosticKind, Severity};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsMetaItem;
use rover_syntax::red::SyntaxElement;

use crate::fixes::add_attr_parentheses_fix::AddAttrParenthesesFix;
use crate::framework::annotator::{HighlightSeverity, ProblemHighlightType};
use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;

/// Detects attributes that require arguments in parentheses but have none, e.g. `#[derive]`.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsAttrWithoutParenthesesInspection;

const ATTRIBUTES_WITH_PARENTHESES: &[&str] = &[
    "link",
    "repr",
    "derive",
    "cfg",
    "cfg_attr",
    "allow",
    "expect",
    "warn",
    "forbid",
    "deny",
    "proc_macro_derive",
];

impl RsLocalInspectionTool for RsAttrWithoutParenthesesInspection {
    fn short_name(&self) -> &'static str {
        "RsAttrWithoutParentheses"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.attr.without.parentheses.display.name", &[])
    }

    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::Error
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        Visitor { holder }.visit(db, element);
    }
}

struct Visitor<'a, 'h> {
    holder: &'a mut RsProblemsHolder<'h>,
}

impl RsWithMacrosInspectionVisitor for Visitor<'_, '_> {
    fn visit_element(&mut self, db: &RoverDb, element: &SyntaxElement) {
        let Some(meta_item) = element
            .as_node()
            .and_then(|node| RsMetaItem::cast(node.clone()))
        else {
            return;
        };
        let meta_item = PsiNode::new(meta_item);
        if !meta_item.is_root_meta_item(db, None) {
            return;
        }
        let Some(name) = meta_item.name(db) else {
            return;
        };
        if ATTRIBUTES_WITH_PARENTHESES.contains(&name.as_str())
            && meta_item.meta_item_args(db).is_none()
        {
            let diagnostic = RsDiagnostic::new(
                meta_item.node_key(),
                RsDiagnosticKind::NoAttrParentheses {
                    element: meta_item.clone(),
                    attr_name: name.clone(),
                },
            );
            let prepared = diagnostic.prepare(db);
            let highlight_type = match prepared.severity {
                Severity::Info => ProblemHighlightType::Information,
                Severity::Warn => ProblemHighlightType::Warning,
                Severity::Error => ProblemHighlightType::GenericError,
                Severity::UnknownSymbol => ProblemHighlightType::LikeUnknownSymbol,
            };
            let fix = AddAttrParenthesesFix::new(meta_item.clone(), name.to_string());
            self.holder.register_problem_with_highlight_type(
                db,
                &meta_item,
                prepared.full_description(),
                highlight_type,
                vec![Box::new(fix)],
            );
        }
    }
}
