//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsAsyncMainFunctionInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::{RsFunctionExt, RsNamedElement};
use rover_core::psi::hardcoded_proc_macro_properties::KnownProcMacroKind;
use rover_core::psi::proc_macro_attribute::ProcMacroAttribute;
use rover_core::utils::rs_diagnostic::{RsDiagnostic, RsDiagnosticKind, Severity};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsFunction;
use rover_syntax::ptr::{NodeKey, SyntaxNodePtr};
use rover_syntax::red::{SyntaxElement, SyntaxToken};

use crate::fixes::add_tokio_main_fix::AddTokioMainFix;
use crate::fixes::remove_element_fix::RemoveElementFix;
use crate::framework::action::LocalQuickFix;
use crate::framework::annotator::{HighlightSeverity, ProblemHighlightType, shift_into_element};
use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;

/// Detects `async fn main` without an attribute macro running an async runtime (E0752).
#[derive(Debug, Clone, Copy, Default)]
pub struct RsAsyncMainFunctionInspection;

impl RsLocalInspectionTool for RsAsyncMainFunctionInspection {
    fn short_name(&self) -> &'static str {
        "RsAsyncMainFunction"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.async.main.function.display.name", &[])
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
        let Some(function) = element
            .as_node()
            .and_then(|node| RsFunction::cast(node.clone()))
        else {
            return;
        };
        let function = PsiNode::new(function);
        let Some(async_) = function.async_(db) else {
            return;
        };
        if !function.is_main(db) {
            return;
        }
        let has_async_main_macro =
            function_proc_macro_kinds(db, &function).contains(&KnownProcMacroKind::AsyncMain);
        let Some(entry_point_name) = function.name(db) else {
            return;
        };
        if has_async_main_macro {
            return;
        }
        let fixes: Vec<Box<dyn LocalQuickFix>> = if function.is_const(db) {
            Vec::new()
        } else {
            vec![
                Box::new(RemoveElementFix::with_element_text(SyntaxElement::Token(
                    async_.clone(),
                ))),
                Box::new(AddTokioMainFix::new(function.clone())),
            ]
        };
        let diagnostic = RsDiagnostic::new(
            token_key(&async_),
            RsDiagnosticKind::AsyncMainFunction {
                entry_point_name,
                fixes: Vec::new(),
            },
        );
        let prepared = diagnostic.prepare(db);
        let highlight_type = match prepared.severity {
            Severity::Info => ProblemHighlightType::Information,
            Severity::Warn => ProblemHighlightType::Warning,
            Severity::Error => ProblemHighlightType::GenericError,
            Severity::UnknownSymbol => ProblemHighlightType::LikeUnknownSymbol,
        };
        let Some(range) = shift_into_element(async_.text_range(), &function) else {
            return;
        };
        self.holder.register_problem_with_highlight_type_and_range(
            db,
            &function,
            prepared.full_description(),
            highlight_type,
            range,
            fixes,
        );
    }
}

fn function_proc_macro_kinds(
    db: &RoverDb,
    function: &PsiNode<RsFunction>,
) -> Vec<KnownProcMacroKind> {
    ProcMacroAttribute::get_hardcoded_proc_macro_attributes(db, function)
}

fn token_key(token: &SyntaxToken) -> NodeKey {
    NodeKey::new(
        token.tree_id(),
        SyntaxNodePtr {
            raw_kind: token.kind(),
            range: token.text_range(),
        },
    )
}
