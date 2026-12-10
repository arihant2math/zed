//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/annotator/RsUnsafeExpressionAnnotator.kt

use rover_base::bundle::RsBundle;
use rover_base::colors::RsColor;
use rover_base::text::TextRange;
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::{
    CfgUtilsExt, RsConstantExt, RsConstantKind, RsElementExt, RsExprExt, RsExprRsBinaryExprExt,
    RsFunctionExt, RsMacroCallExt, RsMacroDefinitionBase, RsMethodCallExt, RsPathExt,
    RsReferenceElement, RsStructItemExt, RsStructKind, RsUnaryExprExt,
};
use rover_core::resolve::ref_::RsReference;
use rover_core::types::consts::const_::{AssignmentOp, BinaryOperator};
use rover_core::types::extensions::ExtensionsRsExprExt;
use rover_core::types::ty::{AnyRsStructOrEnumItemElement, TyKind};
use rover_core::utils::rs_diagnostic::{RsDiagnostic, RsDiagnosticKind, Severity};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{
    RsBinaryExpr, RsCallExpr, RsConstant, RsDotExpr, RsExpr, RsForeignModItem, RsFunction,
    RsMacroExpr, RsParenExpr, RsPathExpr, RsUnaryExpr,
};
use rover_syntax::red::SyntaxElement;

use crate::annotator::annotator_base::AnnotatorBase;
use crate::fixes::add_unsafe_fix::AddUnsafeFix;
use crate::fixes::surround_with_unsafe_fix::SurroundWithUnsafeFix;
use crate::framework::action::LocalQuickFix;
use crate::framework::annotator::{
    AnnotationHolder, HighlightSeverity, ProblemHighlightType, RsAnnotationHolder,
};

const UNSAFE_MACRO_LIST: &[&str] = &["asm"];

/// Since this version taking a raw pointer to a mutable or extern static or to a dereferenced
/// raw pointer is safe.
const SAFE_RAW_BORROW_VERSION: (u64, u64, u64) = (1, 82, 0);

/// Highlights unsafe operations inside unsafe contexts and reports them outside of them: calls
/// of unsafe functions, uses of mutable and extern statics, union field accesses, raw pointer
/// dereferences and unsafe built-in macros.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsUnsafeExpressionAnnotator;

impl RsUnsafeExpressionAnnotator {
    fn annotate_unsafe_call(
        &self,
        db: &RoverDb,
        expr: &PsiNode<RsExpr>,
        holder: &mut RsAnnotationHolder<'_>,
    ) {
        if !expr.exists_after_expansion(db) {
            return;
        }

        if expr.is_in_unsafe_context(db) {
            let text_range = if let Some(call) = expr.cast::<RsCallExpr>() {
                let Some(callee) = call.syntax_node(db).expr() else {
                    return;
                };
                match callee {
                    RsExpr::PathExpr(callee) => {
                        let Some(path) = PsiNode::new(callee).path(db) else {
                            return;
                        };
                        let Some(range) = path.text_range_of_last_segment(db) else {
                            return;
                        };
                        range
                    }
                    callee => callee.syntax().text_range(),
                }
            } else if let Some(dot_expr) = expr.cast::<RsDotExpr>() {
                let Some(call) = dot_expr.syntax_node(db).method_call() else {
                    return;
                };
                PsiNode::new(call).text_range_without_value_arguments(db)
            } else {
                return;
            };
            create_unsafe_annotation(
                holder,
                text_range,
                RsBundle::message("inspection.message.call.to.unsafe.function", &[]),
            );
        } else {
            add_unsafe_error(
                db,
                holder,
                expr,
                RsBundle::message(
                    "inspection.message.call.to.unsafe.function.requires.unsafe.function.or.block",
                    &[],
                ),
            );
        }
    }

    fn annotate_unsafe_static_ref(
        &self,
        db: &RoverDb,
        expr: &PsiNode<RsPathExpr>,
        element: &PsiNode<RsConstant>,
        holder: &mut RsAnnotationHolder<'_>,
    ) {
        let constant_type = match element.constant_kind(db) {
            RsConstantKind::MutStatic => RsBundle::message("inspection.message.mutable", &[]),
            RsConstantKind::Static
                if !element.is_safe(db)
                    && element
                        .parent(db)
                        .is_some_and(|it| it.cast::<RsForeignModItem>().is_some()) =>
            {
                RsBundle::message("inspection.message.extern", &[])
            }
            _ => return,
        };

        let Some(rs_expr) = expr.cast::<RsExpr>() else {
            return;
        };
        if is_safely_raw_borrowed(db, &rs_expr) {
            return;
        }
        if rs_expr.is_in_unsafe_context(db) {
            let Some(range) = expr
                .path(db)
                .and_then(|path| path.text_range_of_last_segment(db))
            else {
                return;
            };
            create_unsafe_annotation(
                holder,
                range,
                RsBundle::message("inspection.message.use.unsafe.static", &[&constant_type]),
            );
        } else {
            add_unsafe_error(
                db,
                holder,
                &rs_expr,
                RsBundle::message(
                    "inspection.message.use.static.unsafe.requires.unsafe.function.or.block",
                    &[&constant_type],
                ),
            );
        }
    }

    pub fn check_dot_expr(
        &self,
        db: &RoverDb,
        o: &PsiNode<RsDotExpr>,
        holder: &mut RsAnnotationHolder<'_>,
    ) {
        let Some(rs_expr) = o.cast::<RsExpr>() else {
            return;
        };
        let dot_expr = o.syntax_node(db);

        if let Some(method_call) = dot_expr.method_call() {
            let Some(function) = PsiNode::new(method_call)
                .reference(db)
                .and_then(|it| it.resolve(db))
                .and_then(|it| it.cast::<PsiNode<RsFunction>>())
            else {
                return;
            };

            if function.is_unsafe_to_call_from(db, o) {
                self.annotate_unsafe_call(db, &rs_expr, holder);
            }
        }

        if let Some(parent) = o.parent(db).and_then(|it| it.cast::<RsBinaryExpr>()) {
            let is_assignment_target = parent.operator_type(db)
                == BinaryOperator::Assignment(AssignmentOp::Eq)
                && parent
                    .syntax_node(db)
                    .left()
                    .is_some_and(|left| left.syntax().node_key() == o.node_key());
            if is_assignment_target {
                return;
            }
        }
        if dot_expr.field_lookup().is_some() {
            let Some(receiver) = o.expr(db) else {
                return;
            };
            let receiver_ty = receiver.type_(db);
            let TyKind::Adt(adt) = receiver_ty.kind() else {
                return;
            };
            let AnyRsStructOrEnumItemElement::StructItem(item) = &adt.item else {
                return;
            };
            if item.struct_kind(db) == RsStructKind::Union && !receiver.is_in_unsafe_context(db) {
                add_unsafe_error(
                    db,
                    holder,
                    &rs_expr,
                    RsBundle::message(
                        "inspection.message.access.to.union.field.unsafe.requires.unsafe.function.or.block",
                        &[],
                    ),
                );
            }
        }
    }

    pub fn check_call(
        &self,
        db: &RoverDb,
        element: &PsiNode<RsCallExpr>,
        holder: &mut RsAnnotationHolder<'_>,
    ) {
        let Some(RsExpr::PathExpr(callee)) = element.syntax_node(db).expr() else {
            return;
        };
        let Some(path) = PsiNode::new(callee).path(db) else {
            return;
        };
        let Some(function) = path
            .reference(db)
            .and_then(|it| it.resolve(db))
            .and_then(|it| it.cast::<PsiNode<RsFunction>>())
        else {
            return;
        };

        if function.is_unsafe_to_call_from(db, element) {
            if let Some(rs_expr) = element.cast::<RsExpr>() {
                self.annotate_unsafe_call(db, &rs_expr, holder);
            }
        }
    }

    pub fn check_path_expr(
        &self,
        db: &RoverDb,
        expr: &PsiNode<RsPathExpr>,
        holder: &mut RsAnnotationHolder<'_>,
    ) {
        let Some(constant) = expr
            .path(db)
            .and_then(|path| path.reference(db))
            .and_then(|it| it.resolve(db))
            .and_then(|it| it.cast::<PsiNode<RsConstant>>())
        else {
            return;
        };
        self.annotate_unsafe_static_ref(db, expr, &constant, holder);
    }

    pub fn check_unary(
        &self,
        db: &RoverDb,
        element: &PsiNode<RsUnaryExpr>,
        holder: &mut RsAnnotationHolder<'_>,
    ) {
        let unary = element.syntax_node(db);
        let Some(mul) = unary.mul() else {
            return;
        };
        let operand_is_pointer = element
            .expr(db)
            .is_some_and(|it| matches!(it.type_(db).kind(), TyKind::Pointer(_)));
        if !operand_is_pointer {
            return;
        }
        let Some(rs_expr) = element.cast::<RsExpr>() else {
            return;
        };
        if is_safely_raw_borrowed(db, &rs_expr) {
            return;
        }

        if rs_expr.is_in_unsafe_context(db) {
            create_unsafe_annotation(
                holder,
                mul.text_range(),
                RsBundle::message("inspection.message.unsafe.dereference.raw.pointer", &[]),
            );
        } else {
            add_unsafe_error(
                db,
                holder,
                &rs_expr,
                RsBundle::message(
                    "inspection.message.dereference.raw.pointer.requires.unsafe.function.or.block",
                    &[],
                ),
            );
        }
    }

    pub fn check_macro_expr(
        &self,
        db: &RoverDb,
        macro_expr: &PsiNode<RsMacroExpr>,
        holder: &mut RsAnnotationHolder<'_>,
    ) {
        let Some(macro_call) = macro_expr.macro_call(db) else {
            return;
        };
        let macro_name = macro_call.macro_name(db);

        if UNSAFE_MACRO_LIST.contains(&macro_name.as_str()) {
            let macro_def = macro_call.resolve_to_macro(db);
            let Some(rs_expr) = macro_expr.cast::<RsExpr>() else {
                return;
            };

            if macro_def.is_some_and(|it| it.has_rustc_builtin_macro(db))
                && !rs_expr.is_in_unsafe_context(db)
            {
                add_unsafe_error(
                    db,
                    holder,
                    &rs_expr,
                    RsBundle::message(
                        "inspection.message.use.unsafe.requires.unsafe.function.or.block",
                        &[&macro_name.as_str()],
                    ),
                );
            }
        }
    }
}

impl AnnotatorBase for RsUnsafeExpressionAnnotator {
    const NAME: &'static str = "RsUnsafeExpressionAnnotator";

    fn annotate_internal(
        &self,
        db: &RoverDb,
        element: &SyntaxElement,
        holder: &mut AnnotationHolder,
    ) {
        let Some(node) = element.clone().into_node() else {
            return;
        };
        let mut holder = RsAnnotationHolder::new(holder);
        if let Some(call_expr) = RsCallExpr::cast(node.clone()) {
            self.check_call(db, &PsiNode::new(call_expr), &mut holder);
        } else if let Some(dot_expr) = RsDotExpr::cast(node.clone()) {
            self.check_dot_expr(db, &PsiNode::new(dot_expr), &mut holder);
        } else if let Some(path_expr) = RsPathExpr::cast(node.clone()) {
            self.check_path_expr(db, &PsiNode::new(path_expr), &mut holder);
        } else if let Some(unary_expr) = RsUnaryExpr::cast(node.clone()) {
            self.check_unary(db, &PsiNode::new(unary_expr), &mut holder);
        } else if let Some(macro_expr) = RsMacroExpr::cast(node) {
            self.check_macro_expr(db, &PsiNode::new(macro_expr), &mut holder);
        }
    }
}

/// Whether `place` is the (possibly parenthesized) operand of `&raw const` or `&raw mut`, where
/// using a mutable or extern static or dereferencing a raw pointer is not an unsafe operation.
fn is_safely_raw_borrowed(db: &RoverDb, place: &PsiNode<RsExpr>) -> bool {
    let mut parent = place.parent(db);
    while let Some(paren) = parent.as_ref().and_then(|it| it.cast::<RsParenExpr>()) {
        parent = paren.parent(db);
    }
    let Some(borrow) = parent.and_then(|it| it.cast::<RsUnaryExpr>()) else {
        return false;
    };
    if borrow.raw(db).is_none() {
        return false;
    }
    let Some(version) = borrow
        .cargo_project(db)
        .and_then(|project| project.rustc_info()?.version.clone())
    else {
        return true;
    };
    let version = &version.semver;
    (version.major, version.minor, version.patch) >= SAFE_RAW_BORROW_VERSION
}

fn create_unsafe_annotation(
    holder: &mut RsAnnotationHolder<'_>,
    text_range: TextRange,
    message: String,
) {
    let holder = &mut *holder.holder;
    if holder.is_batch_mode() {
        return;
    }
    holder
        .new_annotation(HighlightSeverity::Information, message)
        .range(text_range)
        .text_attributes(RsColor::UnsafeCode)
        .create();
}

/// Reports `RsDiagnostic.UnsafeError` for `expr`.
fn add_unsafe_error(
    db: &RoverDb,
    holder: &mut RsAnnotationHolder<'_>,
    expr: &PsiNode<RsExpr>,
    message: String,
) {
    if !expr.exists_after_expansion(db) {
        return;
    }
    let diagnostic = RsDiagnostic::new(
        expr.node_key(),
        RsDiagnosticKind::UnsafeError {
            element: expr.clone(),
            message,
        },
    );
    let prepared = diagnostic.prepare(db);
    let (severity, highlight_type) = match prepared.severity {
        Severity::Info => (
            HighlightSeverity::Information,
            ProblemHighlightType::Information,
        ),
        Severity::Warn => (HighlightSeverity::Warning, ProblemHighlightType::Warning),
        Severity::Error => (HighlightSeverity::Error, ProblemHighlightType::GenericError),
        Severity::UnknownSymbol => (
            HighlightSeverity::Error,
            ProblemHighlightType::LikeUnknownSymbol,
        ),
    };
    let mut fixes: Vec<Box<dyn LocalQuickFix>> =
        vec![Box::new(SurroundWithUnsafeFix::new(expr.clone()))];
    if let Some(fix) = AddUnsafeFix::create(db, &expr.upcast()) {
        fixes.push(Box::new(fix));
    }
    let Some(builder) =
        holder.new_annotation(db, expr, severity, Some(prepared.message()), fixes)
    else {
        return;
    };
    let mut builder = builder
        .tooltip(prepared.full_description())
        .highlight_type(highlight_type);
    if let Some(text_attributes) = prepared.text_attributes {
        builder = builder.text_attributes(text_attributes);
    }
    builder.create();
}
