//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsWrongGenericArgumentsOrderInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{AnyRsElement, PsiElement, PsiNode};
use rover_core::psi::ext::{
    AnyRsGenericParameter, AnyRsMethodOrPath, RsGenericDeclaration, RsPathExt,
    RsTypeArgumentListExt,
};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::utils::rs_diagnostic::{RsDiagnostic, RsDiagnosticKind, Severity};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsExpr, RsLifetime, RsMethodCall, RsPath, RsTypeReference};
use rover_syntax::red::SyntaxElement;

use crate::fixes::convert_to_ty_fix::replace_node;
use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::{ActionContext, LocalQuickFix};
use crate::framework::annotator::{HighlightSeverity, ProblemHighlightType};
use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;
use crate::inspections::rs_wrong_generic_arguments_number_inspection::get_type_arguments_and_declaration;

/// Inspection that detects the E0747 error: generic arguments provided in the wrong order.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsWrongGenericArgumentsOrderInspection;

impl RsWrongGenericArgumentsOrderInspection {
    /// Generic declaration checks don't apply to `Fn` traits and `Self`.
    fn is_path_valid(&self, db: &RoverDb, path: Option<&PsiNode<RsPath>>) -> bool {
        path.is_none_or(|path| path.value_parameter_list(db).is_none() && !path.has_cself(db))
    }

    fn check_generic_arguments(
        &self,
        db: &RoverDb,
        holder: &mut RsProblemsHolder<'_>,
        element: &AnyRsMethodOrPath,
    ) {
        let Some((Some(actual_arguments), declaration)) =
            get_type_arguments_and_declaration(db, element)
        else {
            return;
        };
        let Some(parameter_list) = declaration.type_parameter_list(db) else {
            return;
        };

        let type_arguments = actual_arguments.type_arguments(db);
        let const_arguments = actual_arguments.const_arguments(db);
        let lifetime_arguments = actual_arguments.lifetime_arguments(db);
        let explicit_lifetimes = !lifetime_arguments.is_empty();

        let params = parameter_list
            .stub_children_of_type::<AnyRsGenericParameter>(db)
            .into_iter()
            .filter(|param| match param {
                AnyRsGenericParameter::TypeParameter(_)
                | AnyRsGenericParameter::ConstParameter(_) => true,
                AnyRsGenericParameter::LifetimeParameter(_) => explicit_lifetimes,
            });

        let args = actual_arguments
            .stub_children_of_type::<AnyRsElement>(db)
            .into_iter()
            .filter(|arg| {
                let kind = arg.raw_kind();
                if RsLifetime::can_cast(kind) {
                    explicit_lifetimes
                } else {
                    RsTypeReference::can_cast(kind) || RsExpr::can_cast(kind)
                }
            });

        let kind_name = |arg: &AnyRsElement| -> &'static str {
            if arg
                .cast::<PsiNode<RsTypeReference>>()
                .is_some_and(|arg| type_arguments.contains(&arg))
            {
                "Type"
            } else if const_arguments.contains(arg) {
                "Constant"
            } else {
                "Lifetime"
            }
        };

        for (param, arg) in params.zip(args) {
            let text = match &param {
                AnyRsGenericParameter::TypeParameter(_)
                    if !arg
                        .cast::<PsiNode<RsTypeReference>>()
                        .is_some_and(|arg| type_arguments.contains(&arg)) =>
                {
                    RsBundle::message(
                        "inspection.message.provided.when.type.was.expected",
                        &[&kind_name(&arg)],
                    )
                }
                AnyRsGenericParameter::ConstParameter(_) if !const_arguments.contains(&arg) => {
                    RsBundle::message(
                        "inspection.message.provided.when.constant.was.expected",
                        &[&kind_name(&arg)],
                    )
                }
                AnyRsGenericParameter::LifetimeParameter(_)
                    if !arg
                        .cast::<PsiNode<RsLifetime>>()
                        .is_some_and(|arg| lifetime_arguments.contains(&arg)) =>
                {
                    RsBundle::message(
                        "inspection.message.provided.when.lifetime.was.expected",
                        &[&kind_name(&arg)],
                    )
                }
                _ => continue,
            };
            let fixes: Vec<Box<dyn LocalQuickFix>> =
                if matches!(param, AnyRsGenericParameter::ConstParameter(_))
                    && RsTypeReference::can_cast(arg.raw_kind())
                {
                    vec![Box::new(EncloseInBracesFix {
                        element: arg.clone(),
                    })]
                } else {
                    Vec::new()
                };
            let diagnostic = RsDiagnostic::new(
                arg.node_key(),
                RsDiagnosticKind::WrongOrderOfGenericArguments {
                    error_text: text,
                    fixes: Vec::new(),
                },
            );
            add_to_holder(db, holder, &arg, &diagnostic, fixes);
        }
    }
}

impl RsLocalInspectionTool for RsWrongGenericArgumentsOrderInspection {
    fn short_name(&self) -> &'static str {
        "RsWrongGenericArgumentsOrder"
    }

    fn display_name(&self) -> String {
        RsBundle::message(
            "inspection.rs.wrong.generic.arguments.order.display.name",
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
    inspection: &'a RsWrongGenericArgumentsOrderInspection,
    holder: &'a mut RsProblemsHolder<'h>,
}

impl RsWithMacrosInspectionVisitor for Visitor<'_, '_> {
    fn visit_element(&mut self, db: &RoverDb, element: &SyntaxElement) {
        let Some(node) = element.as_node() else {
            return;
        };
        if let Some(method_call) = RsMethodCall::cast(node.clone()).map(PsiNode::new) {
            self.inspection.check_generic_arguments(
                db,
                self.holder,
                &AnyRsMethodOrPath::from(method_call),
            );
        } else if let Some(path) = RsPath::cast(node.clone()).map(PsiNode::new) {
            if !self.inspection.is_path_valid(db, Some(&path)) {
                return;
            }
            self.inspection.check_generic_arguments(
                db,
                self.holder,
                &AnyRsMethodOrPath::from(path),
            );
        }
    }
}

/// Replaces a type, which is parsed instead of a const argument, with a block `{ type }`.
#[derive(Debug, Clone)]
struct EncloseInBracesFix {
    element: AnyRsElement,
}

impl RsQuickFixBase for EncloseInBracesFix {
    type Element = AnyRsElement;

    fn element(&self) -> &AnyRsElement {
        &self.element
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.enclose.expression.in.braces", &[])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &AnyRsElement) {
        let db = ctx.db;
        let Some(syntax) = element.psi().try_syntax(db) else {
            return;
        };
        let enclosed = RsPsiFactory::new().create_expression(&format!("{{ {} }}", syntax.text()));
        replace_node(ctx, syntax, enclosed.syntax().clone());
    }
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
