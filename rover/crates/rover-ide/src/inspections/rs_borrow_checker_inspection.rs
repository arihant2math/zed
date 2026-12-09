//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsBorrowCheckerInspection.kt

use rover_base::bundle::RsBundle;
use rover_base::experiments::RsExperiments;
use rover_base::openapiext::is_feature_enabled;
use rover_core::psi::element::{
    AnyRsElement, AnyRsInferenceContextOwner, FromPsiNode, PsiElement, PsiNode, RsNode,
};
use rover_core::psi::ext::{
    PsiElementExt, RsExprRsUnaryExprExt, RsFunctionExt, RsReferenceElement, RsSelfParameterExt,
    UnaryOperator,
};
use rover_core::psi::rs_code_fragment::RsCodeFragment;
use rover_core::types::extensions::{ExtensionsRsExprExt, ExtensionsRsInferenceContextOwnerExt};
use rover_core::types::ty::TyKind;
use rover_core::utils::rs_diagnostic::{RsDiagnostic, RsDiagnosticKind, Severity};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{
    RsAsmMacroArgument, RsDotExpr, RsExpr, RsFunction, RsMethodCall, RsUnaryExpr,
};
use rover_syntax::red::{SyntaxElement, TreeOrigin};

use crate::fixes::add_mutable_fix::AddMutableFix;
use crate::fixes::derive_copy_fix::DeriveCopyFix;
use crate::fixes::initialize_with_default_value_fix::InitializeWithDefaultValueFix;
use crate::framework::action::LocalQuickFix;
use crate::framework::annotator::{HighlightSeverity, ProblemHighlightType};
use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;

/// Reports mutable borrows of immutable bindings, uses of moved values and of possibly
/// uninitialized variables, and invalid moves.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsBorrowCheckerInspection;

impl RsLocalInspectionTool for RsBorrowCheckerInspection {
    fn short_name(&self) -> &'static str {
        "RsBorrowChecker"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.borrow.checker.display.name", &[])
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
        let Some(node) = element.as_node() else {
            return;
        };
        let psi = PsiNode::new(RsNode::from(node.clone()));
        if let Some(method_call) = PsiNode::<RsMethodCall>::from_psi_node(psi.clone()) {
            self.visit_method_call(db, &method_call);
        } else if let Some(unary_expr) = PsiNode::<RsUnaryExpr>::from_psi_node(psi.clone()) {
            self.visit_unary_expr(db, &unary_expr);
        } else if let Some(function) = PsiNode::<RsFunction>::from_psi_node(psi) {
            self.visit_function(db, &function);
        }
    }
}

impl Visitor<'_, '_> {
    fn visit_method_call(&mut self, db: &RoverDb, method_call: &PsiNode<RsMethodCall>) {
        let Some(fn_) = method_call
            .reference(db)
            .and_then(|reference| reference.resolve(db))
            .and_then(|resolved| resolved.cast::<PsiNode<RsFunction>>())
        else {
            return;
        };
        let Some(receiver) = method_call
            .parent(db)
            .and_then(|parent| parent.cast::<RsDotExpr>())
            .and_then(|dot_expr| dot_expr.expr(db))
        else {
            return;
        };
        if check_method_requires_mutable(db, &receiver, &fn_) {
            register_problem(db, self.holder, &receiver, &receiver);
        }
    }

    fn visit_unary_expr(&mut self, db: &RoverDb, unary_expr: &PsiNode<RsUnaryExpr>) {
        let Some(expr) = unary_expr.expr(db).filter(|expr| expr.is_immutable(db)) else {
            return;
        };
        if unary_expr.operator_type(db) == UnaryOperator::RefMut {
            register_problem(db, self.holder, &expr, &expr);
        }
    }

    fn visit_function(&mut self, db: &RoverDb, func: &PsiNode<RsFunction>) {
        let used_mir = self.visit_function_using_mir(db, func);

        let Some(owner) = AnyRsInferenceContextOwner::from_psi_node(func.upcast()) else {
            return;
        };
        let Some(borrow_check_result) = owner.borrow_check_result(db) else {
            return;
        };

        // TODO: Remove this check when type inference is implemented for `asm!` macro calls
        if !func
            .descendants_with_macros_of_type::<PsiNode<RsAsmMacroArgument>>(db)
            .is_empty()
        {
            return;
        }

        if !used_mir.analyzed_moves {
            for use_of_moved_value in &borrow_check_result.uses_of_moved_value {
                register_use_of_moved_value_problem(db, self.holder, &use_of_moved_value.use_);
            }
        }

        if !used_mir.analyzed_uninit {
            for use_of_uninitialized in &borrow_check_result.uses_of_uninitialized_variable {
                register_use_of_uninitialized_variable_problem(
                    db,
                    self.holder,
                    &use_of_uninitialized.use_,
                );
            }
        }

        for move_error in &borrow_check_result.move_errors {
            let move_ = move_error
                .from
                .element
                .ancestor_or_self::<PsiNode<RsExpr>>(db);
            if let Some(move_) = move_.and_then(|it| AnyRsElement::from_psi_node(it.upcast())) {
                register_move_problem(db, self.holder, &move_);
            }
        }
    }

    /// Reports the errors found by the MIR borrow checker if the corresponding experimental
    /// features are enabled.
    fn visit_function_using_mir(
        &mut self,
        db: &RoverDb,
        function: &PsiNode<RsFunction>,
    ) -> MirAnalysisStatus {
        let use_mir_move_analysis = is_feature_enabled(RsExperiments::MIR_MOVE_ANALYSIS);
        let use_mir_borrow_checker = is_feature_enabled(RsExperiments::MIR_BORROW_CHECK);
        if !use_mir_borrow_checker && !use_mir_move_analysis {
            return MirAnalysisStatus::NONE;
        }
        let Some(owner) = AnyRsInferenceContextOwner::from_psi_node(function.upcast()) else {
            return MirAnalysisStatus::NONE;
        };
        let Some(result) = owner.mir_borrow_check_result(db) else {
            return MirAnalysisStatus::NONE;
        };
        if use_mir_move_analysis {
            for element in &result.uses_of_moved_value {
                if !is_physical(db, element) {
                    continue;
                }
                let fix = DeriveCopyFix::create_if_compatible(db, element);
                register_diagnostic(
                    db,
                    self.holder,
                    element,
                    RsDiagnosticKind::UseOfMovedValueError { fix: None },
                    boxed_fixes(fix),
                );
            }
        }
        if use_mir_borrow_checker {
            for element in &result.uses_of_uninitialized_variable {
                if !is_physical(db, element) {
                    continue;
                }
                let fix = InitializeWithDefaultValueFix::create_if_compatible(db, element);
                register_diagnostic(
                    db,
                    self.holder,
                    element,
                    RsDiagnosticKind::UseOfUninitializedVariableError { fix: None },
                    boxed_fixes(fix),
                );
            }
            for element in &result.move_out_while_borrowed_values {
                if !is_physical(db, element) {
                    continue;
                }
                register_diagnostic(
                    db,
                    self.holder,
                    element,
                    RsDiagnosticKind::MoveOutWhileBorrowedError,
                    Vec::new(),
                );
            }
        }
        MirAnalysisStatus {
            analyzed_moves: use_mir_move_analysis,
            analyzed_uninit: use_mir_borrow_checker,
        }
    }
}

/// Which analyses of a function were done by the MIR borrow checker.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct MirAnalysisStatus {
    analyzed_moves: bool,
    analyzed_uninit: bool,
}

impl MirAnalysisStatus {
    const NONE: MirAnalysisStatus = MirAnalysisStatus {
        analyzed_moves: false,
        analyzed_uninit: false,
    };
}

fn register_problem(
    db: &RoverDb,
    holder: &mut RsProblemsHolder<'_>,
    expr: &PsiNode<RsExpr>,
    name_expr: &PsiNode<RsExpr>,
) {
    if is_physical(db, expr) && is_physical(db, name_expr) {
        let fix = AddMutableFix::create_if_compatible(db, name_expr);
        holder.register_problem(
            db,
            expr,
            RsBundle::message(
                "inspection.message.cannot.borrow.immutable.local.variable.as.mutable",
                &[&name_expr.text(db)],
            ),
            boxed_fixes(fix),
        );
    }
}

fn register_use_of_moved_value_problem(
    db: &RoverDb,
    holder: &mut RsProblemsHolder<'_>,
    use_: &AnyRsElement,
) {
    if is_physical(db, use_) {
        let fix = DeriveCopyFix::create_if_compatible(db, use_);
        holder.register_problem(
            db,
            use_,
            RsBundle::message("inspection.message.use.moved.value", &[]),
            boxed_fixes(fix),
        );
    }
}

fn register_move_problem(db: &RoverDb, holder: &mut RsProblemsHolder<'_>, element: &AnyRsElement) {
    if is_physical(db, element) {
        holder.register_problem(
            db,
            element,
            RsBundle::message("inspection.message.cannot.move", &[]),
            Vec::new(),
        );
    }
}

fn register_use_of_uninitialized_variable_problem(
    db: &RoverDb,
    holder: &mut RsProblemsHolder<'_>,
    use_: &AnyRsElement,
) {
    if is_physical(db, use_) {
        let fix = InitializeWithDefaultValueFix::create_if_compatible(db, use_);
        holder.register_problem(
            db,
            use_,
            RsBundle::message(
                "inspection.message.use.possibly.uninitialized.variable",
                &[],
            ),
            boxed_fixes(fix),
        );
    }
}

/// Reports the diagnostic of `kind` for `element` with `fixes`, like `RsDiagnostic.addToHolder`.
fn register_diagnostic(
    db: &RoverDb,
    holder: &mut RsProblemsHolder<'_>,
    element: &AnyRsElement,
    kind: RsDiagnosticKind,
    fixes: Vec<Box<dyn LocalQuickFix>>,
) {
    let prepared = RsDiagnostic::new(element.node_key(), kind).prepare(db);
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

fn boxed_fixes(fix: Option<impl LocalQuickFix + 'static>) -> Vec<Box<dyn LocalQuickFix>> {
    fix.into_iter()
        .map(|fix| Box::new(fix) as Box<dyn LocalQuickFix>)
        .collect()
}

/// Whether the element belongs to a real tree rather than to an in-memory copy, such as a
/// completion copy of a file or a synthetic tree.
fn is_physical(db: &RoverDb, element: &impl PsiElement) -> bool {
    if element.tree_id().is_physical() {
        return true;
    }
    let root = element.syntax(db).root();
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

/// Whether calling the method `fn_` on `receiver` borrows an immutable binding mutably.
fn check_method_requires_mutable(
    db: &RoverDb,
    receiver: &PsiNode<RsExpr>,
    fn_: &PsiNode<RsFunction>,
) -> bool {
    let Some(self_parameter) = fn_.self_parameter(db) else {
        return false;
    };
    if receiver.is_immutable(db)
        && self_parameter.mutability(db).is_mut()
        && self_parameter.is_ref(db)
    {
        return match receiver.type_(db).kind() {
            TyKind::Reference(reference) => !reference.mutability.is_mut(),
            _ => true,
        };
    }
    false
}
