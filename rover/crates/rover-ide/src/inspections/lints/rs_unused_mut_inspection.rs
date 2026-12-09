//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/lints/RsUnusedMutInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::injected::rs_doctest_language_injector::RsDoctestLanguageInjectorRsElementExt as _;
use rover_core::psi::element::{PsiElement as _, PsiNode, RsNode};
use rover_core::psi::ext::{
    RsElementExt as _, RsFunctionExt as _, RsMacroCallExt as _, RsPatBindingExt as _,
    RsReferenceElement as _, RsSelfParameterExt as _,
};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsBinaryExpr, RsBindingMode, RsFormatMacroArgument, RsFunction, RsMacroCall, RsMethodCall,
    RsPatBinding, RsUnaryExpr,
};
use rover_syntax::red::SyntaxElement;

use crate::fixes::remove_element_fix::RemoveElementFix;
use crate::framework::annotator::{HighlightSeverity, RsProblemsHolder};
use crate::inspections::RsLocalInspectionTool;
use crate::inspections::lints::rs_lint::RsLint;
use crate::inspections::lints::rs_lint_highlighting_type::RsLintHighlightingType;
use crate::inspections::lints::rs_lint_inspection::{RsLintInspection, node_of};

/// Reports `mut` on bindings that are never mutated (`unused_mut`).
#[derive(Debug, Default, Clone, Copy)]
pub struct RsUnusedMutInspection;

impl RsUnusedMutInspection {
    fn visit_binding_mode(
        &self,
        db: &RoverDb,
        o: &PsiNode<RsBindingMode>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        let Some(pat_binding) = o
            .parent(db)
            .and_then(|parent| parent.cast::<RsPatBinding>())
        else {
            return;
        };
        if !pat_binding.mutability(db).is_mut() || pat_binding.is_doctest_injection(db) {
            return;
        }
        let needs_mut = pat_binding
            .search_references_after_expansion(db)
            .iter()
            .filter_map(|reference| reference.element().parent(db))
            .any(|occurrence| self.check_occurrence_need_mutable(db, &occurrence));
        if needs_mut {
            return;
        }
        let Some(mut_) = o.syntax_node(db).mut_() else {
            return;
        };
        let Some(range) = mut_.text_range().checked_sub(o.text_range().start()) else {
            return;
        };
        self.register_lint_problem_with_range_in_element(
            db,
            holder,
            o,
            RsBundle::message("inspection.message.unused.mut", &[]),
            range,
            RsLintHighlightingType::UNUSED_SYMBOL,
            vec![Box::new(RemoveElementFix::with_element_text(
                SyntaxElement::Token(mut_),
            ))],
        );
    }

    /// Whether the usage of a binding whose path is `occurrence` requires the binding to be
    /// mutable. Usages that cannot be analyzed are assumed to require it.
    pub fn check_occurrence_need_mutable(
        &self,
        db: &RoverDb,
        occurrence: &PsiNode<RsNode>,
    ) -> bool {
        let Some(parent) = occurrence.parent(db) else {
            return true;
        };
        match parent.kind() {
            SyntaxKind::UNARY_EXPR => {
                let Some(expr) = parent.cast::<RsUnaryExpr>() else {
                    return true;
                };
                is_mutable(db, &expr) || expr.syntax_node(db).mul().is_some()
            }
            SyntaxKind::BINARY_EXPR => {
                let Some(left) = parent
                    .cast::<RsBinaryExpr>()
                    .and_then(|expr| expr.syntax_node(db).left())
                else {
                    return true;
                };
                PsiNode::new(RsNode::from(left.syntax().clone())) == *occurrence
            }
            SyntaxKind::METHOD_CALL => {
                let Some(function) = parent
                    .cast::<RsMethodCall>()
                    .and_then(|call| call.reference(db))
                    .and_then(|reference| reference.resolve(db))
                    .and_then(|resolved| resolved.cast::<PsiNode<RsFunction>>())
                else {
                    return true;
                };
                let Some(self_parameter) = function.self_parameter(db) else {
                    return true;
                };
                self_parameter.mutability(db).is_mut()
            }
            SyntaxKind::TUPLE_EXPR => {
                let Some(expr) = parent
                    .parent(db)
                    .and_then(|grandparent| grandparent.cast::<RsUnaryExpr>())
                else {
                    return true;
                };
                is_mutable(db, &expr)
            }
            SyntaxKind::VALUE_ARGUMENT_LIST
            | SyntaxKind::EXPR_MACRO_ARGUMENT
            | SyntaxKind::VEC_MACRO_ARGUMENT
            | SyntaxKind::ASSERT_MACRO_ARGUMENT
            | SyntaxKind::CONCAT_MACRO_ARGUMENT
            | SyntaxKind::ENV_MACRO_ARGUMENT => false,
            SyntaxKind::FORMAT_MACRO_ARG => {
                let Some(arg_list) = parent.context_strict::<PsiNode<RsFormatMacroArgument>>(db)
                else {
                    return true;
                };
                let Some(macro_call) = arg_list.context_strict::<PsiNode<RsMacroCall>>(db) else {
                    return true;
                };
                let macro_name = macro_call.macro_name(db);
                if macro_name != "write" && macro_name != "writeln" {
                    return false;
                }
                let first = arg_list.syntax_node(db).format_macro_arg_list().next();
                first.is_some_and(|first| {
                    PsiNode::new(RsNode::from(first.syntax().clone())) == parent
                })
            }
            _ => true,
        }
    }
}

impl RsLocalInspectionTool for RsUnusedMutInspection {
    fn short_name(&self) -> &'static str {
        "RsUnusedMut"
    }

    fn display_name(&self) -> String {
        RsBundle::message("no.mutable.required", &[])
    }

    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::WeakWarning
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        if let Some(binding_mode) = node_of::<RsBindingMode>(element) {
            self.visit_binding_mode(db, &binding_mode, holder);
        }
    }
}

impl RsLintInspection for RsUnusedMutInspection {
    fn get_lint(&self, _element: &PsiNode<RsNode>) -> Option<RsLint> {
        Some(RsLint::UnusedMut)
    }
}

/// `&mut expr`
fn is_mutable(db: &RoverDb, expr: &PsiNode<RsUnaryExpr>) -> bool {
    expr.syntax_node(db).mut_().is_some()
}
