//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsWrongGenericArgumentsNumberInspection.kt

use std::cmp::Ordering;

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{PsiElement, PsiNode};
use rover_core::psi::ext::{
    AnyRsGenericDeclaration, AnyRsMethodOrPath, RsGenericDeclarationExt, RsMethodOrPath, RsPathExt,
    RsReferenceElement, RsTypeArgumentListExt,
};
use rover_core::utils::rs_diagnostic::{RsDiagnostic, RsDiagnosticKind, Severity};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsMethodCall, RsPath, RsTypeArgumentList};
use rover_syntax::red::SyntaxElement;

use crate::fixes::add_generic_arguments::AddGenericArguments;
use crate::fixes::remove_generic_arguments::RemoveGenericArguments;
use crate::framework::action::LocalQuickFix;
use crate::framework::annotator::{HighlightSeverity, ProblemHighlightType};
use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;

/// Inspection that detects the E0107 error: a wrong number of generic arguments.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsWrongGenericArgumentsNumberInspection;

impl RsWrongGenericArgumentsNumberInspection {
    /// Generic declaration checks don't apply to `Fn` traits and `Self`.
    fn is_path_valid(&self, db: &RoverDb, path: Option<&PsiNode<RsPath>>) -> bool {
        path.is_none_or(|path| path.value_parameter_list(db).is_none() && !path.has_cself(db))
    }

    fn check_type_arguments(
        &self,
        db: &RoverDb,
        holder: &mut RsProblemsHolder<'_>,
        element: &AnyRsMethodOrPath,
    ) {
        let Some((actual_arguments, declaration)) = get_type_arguments_and_declaration(db, element)
        else {
            return;
        };

        let actual_type_args = actual_arguments
            .as_ref()
            .map_or(0, |arguments| arguments.type_arguments(db).len());
        let actual_const_args = actual_arguments
            .as_ref()
            .map_or(0, |arguments| arguments.const_arguments(db).len());
        let actual_args = actual_type_args + actual_const_args;

        let expected_total_type_params = declaration.type_parameters(db).len();
        let expected_total_const_params = declaration.const_parameters(db).len();
        let expected_total_params = expected_total_type_params + expected_total_const_params;

        if actual_args == expected_total_params {
            return;
        }

        let expected_required_params = declaration.required_generic_parameters(db).len();
        let min_required_params = match element.parent(db).map(|parent| parent.kind()) {
            Some(SyntaxKind::PATH_TYPE | SyntaxKind::TRAIT_REF) => 0,
            _ => 1,
        };

        let error_text = if actual_args > expected_total_params {
            if expected_required_params != expected_total_params {
                format!("at most {expected_total_params}")
            } else {
                expected_total_params.to_string()
            }
        } else if (min_required_params..expected_required_params).contains(&actual_args) {
            if expected_required_params != expected_total_params {
                format!("at least {expected_required_params}")
            } else {
                expected_total_params.to_string()
            }
        } else {
            return;
        };

        let have_type_params = expected_total_type_params > 0 || actual_type_args > 0;
        let have_const_params = expected_total_const_params > 0 || actual_const_args > 0;
        let argument_name = match (have_type_params, have_const_params) {
            (true, false) => "type",
            (false, true) => "const",
            _ => "generic",
        };

        let problem_text = RsBundle::message(
            "inspection.message.wrong.number.arguments.expected.found",
            &[&argument_name, &error_text, &actual_args],
        );
        let fixes = get_fixes(
            db,
            &declaration,
            element,
            actual_args,
            expected_total_params,
        );

        let diagnostic = RsDiagnostic::new(
            element.node_key(),
            RsDiagnosticKind::WrongNumberOfGenericArguments {
                error_text: problem_text,
                fixes: Vec::new(),
            },
        );
        add_to_holder(db, holder, element, &diagnostic, fixes);
    }
}

impl RsLocalInspectionTool for RsWrongGenericArgumentsNumberInspection {
    fn short_name(&self) -> &'static str {
        "RsWrongGenericArgumentsNumber"
    }

    fn display_name(&self) -> String {
        RsBundle::message(
            "inspection.rs.wrong.generic.arguments.number.display.name",
            &[],
        )
    }

    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::Error
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        Visitor {
            inspection: self,
            holder,
        }
        .visit(db, element);
    }
}

struct Visitor<'a, 'h> {
    inspection: &'a RsWrongGenericArgumentsNumberInspection,
    holder: &'a mut RsProblemsHolder<'h>,
}

impl RsWithMacrosInspectionVisitor for Visitor<'_, '_> {
    fn visit_element(&mut self, db: &RoverDb, element: &SyntaxElement) {
        let Some(node) = element.as_node() else {
            return;
        };
        if let Some(method_call) = RsMethodCall::cast(node.clone()).map(PsiNode::new) {
            self.inspection.check_type_arguments(
                db,
                self.holder,
                &AnyRsMethodOrPath::from(method_call),
            );
        } else if let Some(path) = RsPath::cast(node.clone()).map(PsiNode::new) {
            if !self.inspection.is_path_valid(db, Some(&path)) {
                return;
            }
            self.inspection
                .check_type_arguments(db, self.holder, &AnyRsMethodOrPath::from(path));
        }
    }
}

/// Removes the extra generic arguments, or adds the missing ones.
fn get_fixes(
    db: &RoverDb,
    declaration: &AnyRsGenericDeclaration,
    element: &AnyRsMethodOrPath,
    actual_args: usize,
    expected_total_params: usize,
) -> Vec<Box<dyn LocalQuickFix>> {
    match actual_args.cmp(&expected_total_params) {
        Ordering::Greater => vec![Box::new(RemoveGenericArguments::new(
            element.clone(),
            expected_total_params,
            actual_args,
        ))],
        Ordering::Less => vec![Box::new(AddGenericArguments::new(
            db,
            declaration.clone(),
            element.clone(),
        ))],
        Ordering::Equal => Vec::new(),
    }
}

/// The generic arguments of the path or method call and the generic declaration it resolves
/// to; `None` if it doesn't resolve to a generic declaration.
pub fn get_type_arguments_and_declaration(
    db: &RoverDb,
    path_or_method_call: &AnyRsMethodOrPath,
) -> Option<(Option<PsiNode<RsTypeArgumentList>>, AnyRsGenericDeclaration)> {
    let (arguments, resolved) = match path_or_method_call {
        AnyRsMethodOrPath::Path(path) => (
            path.type_argument_list(db),
            path.reference(db)
                .and_then(|reference| reference.resolve(db)),
        ),
        AnyRsMethodOrPath::MethodCall(method_call) => (
            RsMethodOrPath::type_argument_list(method_call, db),
            method_call
                .reference(db)
                .and_then(|reference| reference.resolve(db)),
        ),
    };
    let declaration = resolved?.cast::<AnyRsGenericDeclaration>()?;
    Some((arguments, declaration))
}

fn add_to_holder(
    db: &RoverDb,
    holder: &mut RsProblemsHolder<'_>,
    element: &impl PsiElement,
    diagnostic: &RsDiagnostic,
    fixes: Vec<Box<dyn LocalQuickFix>>,
) {
    let prepared = diagnostic.prepare(db);
    let highlight_type = match prepared.severity {
        Severity::Info => ProblemHighlightType::Information,
        Severity::Warn => ProblemHighlightType::Warning,
        Severity::Error => ProblemHighlightType::GenericError,
        Severity::UnknownSymbol => ProblemHighlightType::LikeUnknownSymbol,
    };
    holder.register_problem_with_highlight_type(
        db,
        element,
        prepared.full_description(),
        highlight_type,
        fixes,
    );
}
