//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsApproxConstantInspection.kt

use std::f64::consts;

use rover_base::bundle::RsBundle;
use rover_cargo::util::rust_crate_util::AutoInjectedCrates;
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::RsLitExprExt;
use rover_core::psi::rs_file::Attributes;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::types::extensions::ExtensionsRsExprExt;
use rover_core::types::ty::ty::TyKind;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsExpr, RsLitExpr};
use rover_syntax::red::SyntaxElement;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::framework::action::{ActionContext, LocalQuickFix};
use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;
use crate::utils::import::ImportUtilsRsElementExt;

/// Detects float literals approximating a constant of `std::f64::consts` (or `f32`).
#[derive(Debug, Clone, Copy, Default)]
pub struct RsApproxConstantInspection;

const KNOWN_CONSTS: &[PredefinedConstant] = &[
    PredefinedConstant::new("E", consts::E, 4),
    PredefinedConstant::new("FRAC_1_PI", consts::FRAC_1_PI, 4),
    PredefinedConstant::new("FRAC_1_SQRT_2", consts::FRAC_1_SQRT_2, 5),
    PredefinedConstant::new("FRAC_2_PI", consts::FRAC_2_PI, 5),
    PredefinedConstant::new("FRAC_2_SQRT_PI", consts::FRAC_2_SQRT_PI, 5),
    PredefinedConstant::new("FRAC_PI_2", consts::FRAC_PI_2, 5),
    PredefinedConstant::new("FRAC_PI_3", consts::FRAC_PI_3, 5),
    PredefinedConstant::new("FRAC_PI_4", consts::FRAC_PI_4, 5),
    PredefinedConstant::new("FRAC_PI_6", consts::FRAC_PI_6, 5),
    PredefinedConstant::new("FRAC_PI_8", consts::FRAC_PI_8, 5),
    PredefinedConstant::new("LN_10", consts::LN_10, 5),
    PredefinedConstant::new("LN_2", consts::LN_2, 5),
    PredefinedConstant::new("LOG10_E", consts::LOG10_E, 5),
    PredefinedConstant::new("LOG2_E", consts::LOG2_E, 5),
    PredefinedConstant::new("PI", consts::PI, 3),
    PredefinedConstant::new("SQRT_2", consts::SQRT_2, 5),
];

impl RsLocalInspectionTool for RsApproxConstantInspection {
    fn short_name(&self) -> &'static str {
        "RsApproxConstant"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.approx.constant.display.name", &[])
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
        let Some(lit_expr) = element
            .as_node()
            .and_then(|node| RsLitExpr::cast(node.clone()))
        else {
            return;
        };
        let lit = PsiNode::new(lit_expr);
        let Some(value) = lit.float_value(db) else {
            return;
        };
        let Some(constant) = KNOWN_CONSTS.iter().find(|it| it.matches(value)) else {
            return;
        };
        let lib = match lit.stdlib_attributes(db) {
            Attributes::None => AutoInjectedCrates::STD,
            Attributes::NoStd => AutoInjectedCrates::CORE,
            Attributes::NoCore => return,
        };
        let float_type = lit
            .cast::<RsExpr>()
            .map(|expr| expr.type_(db))
            .and_then(|ty| match ty.kind() {
                TyKind::Float(float, _) => Some(float.name()),
                _ => None,
            })
            .unwrap_or("f64");
        let path = RsBundle::message(
            "inspection.message.consts",
            &[&lib, &float_type, &constant.name],
        );
        let fix = ReplaceWithPredefinedQuickFix {
            element: lit.clone(),
            path: path.clone(),
        };
        self.holder.register_problem(
            db,
            &lit,
            RsBundle::message(
                "inspection.message.approximate.value.found.consider.using.it.directly",
                &[&path],
            ),
            vec![Box::new(fix)],
        );
    }
}

/// A constant of `core::f64::consts` that a float literal can approximate.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PredefinedConstant {
    pub name: &'static str,
    pub value: f64,
    /// The number of fractional digits a literal must match to approximate the constant.
    pub min_digits: i32,
}

impl PredefinedConstant {
    pub const fn new(name: &'static str, value: f64, min_digits: i32) -> PredefinedConstant {
        PredefinedConstant {
            name,
            value,
            min_digits,
        }
    }

    pub fn matches(&self, value: f64) -> bool {
        (value - self.value).abs() < self.accuracy()
    }

    fn accuracy(&self) -> f64 {
        0.1f64.powi(self.min_digits)
    }
}

/// Replaces the literal with the path of the predefined constant.
struct ReplaceWithPredefinedQuickFix {
    element: PsiNode<RsLitExpr>,
    path: String,
}

impl LocalQuickFix for ReplaceWithPredefinedQuickFix {
    fn name(&self) -> String {
        RsBundle::message("intention.name.replace.with2", &[&self.path])
    }

    fn family_name(&self) -> String {
        RsBundle::message(
            "intention.family.name.replace.with.predefined.constant",
            &[],
        )
    }

    fn apply(&self, ctx: &mut ActionContext<'_>) {
        let Some(node) = self.element.try_syntax(ctx.db) else {
            return;
        };
        let Some(path_expr) = RsPsiFactory::new().try_create_expression(&self.path) else {
            tracing::warn!("cannot create an expression from `{}`", self.path);
            return;
        };
        let mut editor = SyntaxEditor::new(node.parent().unwrap_or_else(|| node.clone()));
        editor.replace(node, path_expr.syntax().clone());
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot replace the literal with `{}`: {error}", self.path);
        }
    }

    fn supports_macros(&self) -> bool {
        true
    }
}
