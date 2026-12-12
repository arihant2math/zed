//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/presentation/RsPsiRenderer.kt

use std::cell::{OnceCell, Ref, RefCell};
use std::iter;

use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::escapes::escape_rust_into;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsArrayType, RsBinaryExpr, RsBlockExpr, RsConstParameter, RsExpr, RsFnPointerType,
    RsForLifetimes, RsFunction, RsInferType, RsLifetime, RsLifetimeParamBounds,
    RsLifetimeParameter, RsLitExpr, RsMacroType, RsNeverType, RsParenType, RsPath, RsPathExpr,
    RsPathType, RsPolybound, RsRefLikeType, RsRetType, RsSelfParameter, RsTraitRef, RsTraitType,
    RsTupleType, RsTypeAlias, RsTypeParamBounds, RsTypeParameter, RsTypeParameterList, RsTypeQual,
    RsTypeReference, RsUnaryExpr, RsUnitType, RsValueParameter, RsValueParameterList,
    RsWhereClause, RsWherePred,
};
use rover_syntax::parser::rust_parser_util::PathParsingMode;
use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;

use crate::import::{
    ImportCandidate, ImportCandidatesCollector, ImportContext, Type as ImportContextType,
};
use crate::presentation::type_rendering::TypeRenderingExt;
use crate::psi::element::{
    AnyRsElement, AnyRsMod, AnyRsNamedElement, FromPsiNode, PsiElement, PsiNode, RsNode,
};
use crate::psi::ext::{
    AnyRsAbstractable, AnyRsMacroDefinitionBase, AnyRsQualifiedNamedElement,
    OverloadableBinaryOperator, RsAbstractableExt, RsArrayTypeExt, RsBlockExprExt, RsBlockExt,
    RsElementExt, RsExprRsBinaryExprExt, RsExprRsUnaryExprExt, RsFnPointerTypeExt, RsFunctionExt,
    RsLitExprExt, RsMacroCallExt, RsNamedElement, RsNamedElementExt, RsPathExt, RsPolyboundExt,
    RsQualifiedNamedElement, RsRefLikeTypeExt, RsReferenceElement, RsReferenceElementBase,
    RsSelfParameterExt, RsTraitTypeExt, RsUnsafetyOwner, RsValueParameterExt,
};
use crate::psi::rs_code_fragment_factory::RsCodeFragmentFactory;
use crate::resolve::name_resolution::process_nested_scopes_upwards;
use crate::resolve::namespace::{NamespaceRsNamedElementExt, TYPES_N_VALUES};
use crate::resolve::processors::{AnyScopeEntry, create_processor};
use crate::resolve::scope_entry::{Namespace, ScopeEntry};
use crate::stubs::stub_implementations::RsStubLiteralKind;
use crate::types::consts::const_::{
    AssignmentOp, BinaryOperator, BoolOp, ConstKind, LogicOp, UnaryOperator,
};
use crate::types::extensions::{ExtensionsRsExprExt, ExtensionsRsTypeReferenceExt};
use crate::types::infer::fold::FoldExt;
use crate::types::infer::ty_lowering::TyLoweringExt;
use crate::types::regions::region::Region;
use crate::types::rs_psi_substitution::{RsPsiSubstitution, TypeValue, Value};
use crate::types::substitution::Substitution;
use crate::types::ty::{Ty, TyInteger, TyKind, TyPrimitive};
use crate::utils::evaluation::PathExprResolver;
use crate::utils::evaluation::const_expr_evaluator::ConstExprEvaluatorRsExprExt;

pub trait RsPsiRendererRsTypeReferenceExt {
    /// Returns the text of the element without switching to AST (loses non-stubbed parts of PSI).
    fn get_stub_only_text(
        &self,
        db: &RoverDb,
        subst: &Substitution,
        render_lifetimes: bool,
        short_paths: bool,
    ) -> String;
}

impl RsPsiRendererRsTypeReferenceExt for PsiNode<RsTypeReference> {
    fn get_stub_only_text(
        &self,
        db: &RoverDb,
        subst: &Substitution,
        render_lifetimes: bool,
        short_paths: bool,
    ) -> String {
        let options = PsiRenderingOptions {
            render_lifetimes,
            short_paths,
            ..PsiRenderingOptions::default()
        };
        TypeSubstitutingPsiRenderer::new(options, subst.clone()).render_type_reference(db, self)
    }
}

pub trait RsPsiRendererRsValueParameterListExt {
    /// Returns the text of the element without switching to AST (loses non-stubbed parts of PSI).
    fn get_stub_only_text(
        &self,
        db: &RoverDb,
        subst: &Substitution,
        render_lifetimes: bool,
    ) -> String;
}

impl RsPsiRendererRsValueParameterListExt for PsiNode<RsValueParameterList> {
    fn get_stub_only_text(
        &self,
        db: &RoverDb,
        subst: &Substitution,
        render_lifetimes: bool,
    ) -> String {
        let options = PsiRenderingOptions {
            render_lifetimes,
            ..PsiRenderingOptions::default()
        };
        TypeSubstitutingPsiRenderer::new(options, subst.clone())
            .render_value_parameter_list(db, self)
    }
}

pub trait RsPsiRendererRsExprExt {
    /// Renders the expression as a constant. `expected_ty` defaults to the inferred type of the
    /// expression.
    fn get_stub_only_text(
        &self,
        db: &RoverDb,
        subst: &Substitution,
        expected_ty: Option<&Ty>,
    ) -> String;
}

impl RsPsiRendererRsExprExt for PsiNode<RsExpr> {
    fn get_stub_only_text(
        &self,
        db: &RoverDb,
        subst: &Substitution,
        expected_ty: Option<&Ty>,
    ) -> String {
        TypeSubstitutingPsiRenderer::new(PsiRenderingOptions::default(), subst.clone())
            .render_const_expr(db, self, expected_ty)
    }
}

pub trait RsPsiRendererRsTraitRefExt {
    /// Returns the text of the element without switching to AST (loses non-stubbed parts of PSI).
    fn get_stub_only_text(
        &self,
        db: &RoverDb,
        subst: &Substitution,
        render_lifetimes: bool,
    ) -> String;
}

impl RsPsiRendererRsTraitRefExt for PsiNode<RsTraitRef> {
    fn get_stub_only_text(
        &self,
        db: &RoverDb,
        subst: &Substitution,
        render_lifetimes: bool,
    ) -> String {
        let options = PsiRenderingOptions {
            render_lifetimes,
            ..PsiRenderingOptions::default()
        };
        TypeSubstitutingPsiRenderer::new(options, subst.clone()).render_trait_ref(db, self)
    }
}

pub trait RsPsiRendererExt: PsiRenderer {
    fn render_type_reference(&self, db: &RoverDb, ref_: &PsiNode<RsTypeReference>) -> String {
        let mut sb = String::new();
        self.append_type_reference(db, &mut sb, ref_);
        sb
    }

    fn render_trait_ref(&self, db: &RoverDb, ref_: &PsiNode<RsTraitRef>) -> String {
        let mut sb = String::new();
        if let Some(path) = ref_.path(db) {
            self.append_path(db, &mut sb, &path);
        }
        sb
    }

    /// Renders a constant expression. `expected_ty` defaults to the inferred type of `expr`.
    fn render_const_expr(
        &self,
        db: &RoverDb,
        expr: &PsiNode<RsExpr>,
        expected_ty: Option<&Ty>,
    ) -> String {
        let mut sb = String::new();
        self.append_const_expr(db, &mut sb, expr, expected_ty);
        sb
    }

    fn render_value_parameter_list(
        &self,
        db: &RoverDb,
        list: &PsiNode<RsValueParameterList>,
    ) -> String {
        let mut sb = String::new();
        self.append_value_parameter_list(db, &mut sb, list);
        sb
    }

    fn render_function_signature(&self, db: &RoverDb, fn_: &PsiNode<RsFunction>) -> String {
        let mut sb = String::new();
        self.append_function_signature(db, &mut sb, fn_);
        sb
    }

    fn render_type_alias_signature(
        &self,
        db: &RoverDb,
        ta: &PsiNode<RsTypeAlias>,
        render_bounds: bool,
    ) -> String {
        let mut sb = String::new();
        self.append_type_alias_signature(db, &mut sb, ta, render_bounds);
        sb
    }
}

impl<R: PsiRenderer + ?Sized> RsPsiRendererExt for R {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PsiRenderingOptions {
    pub render_lifetimes: bool,
    /// Related to [`PsiRenderer::append_function_signature`].
    pub render_generics_and_where: bool,
    /// If `true`, renders `Bar` instead of `foo::Bar`.
    pub short_paths: bool,
}

impl Default for PsiRenderingOptions {
    fn default() -> PsiRenderingOptions {
        PsiRenderingOptions {
            render_lifetimes: true,
            render_generics_and_where: true,
            short_paths: true,
        }
    }
}

/// Renders PSI elements back to source text, reading only stubbed parts where possible.
/// Implementations override individual `append_*` methods to customize the output.
pub trait PsiRenderer {
    fn options(&self) -> &PsiRenderingOptions;

    fn render_lifetimes(&self) -> bool {
        self.options().render_lifetimes
    }

    fn render_generics_and_where(&self) -> bool {
        self.options().render_generics_and_where
    }

    fn short_paths(&self) -> bool {
        self.options().short_paths
    }

    fn append_function_signature(&self, db: &RoverDb, sb: &mut String, fn_: &PsiNode<RsFunction>) {
        if fn_.is_async(db) {
            sb.push_str("async ");
        }
        if RsFunctionExt::is_const(fn_, db) {
            sb.push_str("const ");
        }
        if fn_.is_unsafe(db) {
            sb.push_str("unsafe ");
        }
        if fn_.is_actually_extern(db) {
            sb.push_str("extern ");
            if let Some(abi_name) = fn_.literal_abi_name(db) {
                sb.push('"');
                sb.push_str(&abi_name);
                sb.push_str("\" ");
            }
        }
        sb.push_str("fn ");
        sb.push_str(&fn_.escaped_name(db).unwrap_or_default());
        if self.render_generics_and_where()
            && let Some(type_parameter_list) = fn_.type_parameter_list(db)
        {
            self.append_type_parameter_list(db, sb, &type_parameter_list);
        }
        if let Some(value_parameter_list) = fn_.value_parameter_list(db) {
            self.append_value_parameter_list(db, sb, &value_parameter_list);
        }
        if let Some(ret_type) = fn_.ret_type(db) {
            sb.push_str(" -> ");
            if let Some(ret_type_reference) = ret_type.type_reference(db) {
                self.append_type_reference(db, sb, &ret_type_reference);
            }
        }
        if self.render_generics_and_where()
            && let Some(where_clause) = fn_.where_clause(db)
        {
            append_where_clause(self, db, sb, &where_clause);
        }
    }

    fn append_type_alias_signature(
        &self,
        db: &RoverDb,
        sb: &mut String,
        ta: &PsiNode<RsTypeAlias>,
        render_bounds: bool,
    ) {
        sb.push_str("type ");
        sb.push_str(&ta.escaped_name(db).unwrap_or_default());
        if self.render_generics_and_where()
            && let Some(type_parameter_list) = ta.type_parameter_list(db)
        {
            self.append_type_parameter_list(db, sb, &type_parameter_list);
        }
        if self.render_generics_and_where() {
            for where_clause in ta.where_clause_list(db) {
                append_where_clause(self, db, sb, &where_clause);
            }
        }
        if render_bounds && let Some(type_param_bounds) = ta.type_param_bounds(db) {
            append_type_param_bounds(self, db, sb, &type_param_bounds);
        }
    }

    fn append_type_parameter_list(
        &self,
        db: &RoverDb,
        sb: &mut String,
        list: &PsiNode<RsTypeParameterList>,
    ) {
        sb.push('<');
        let mut first = true;
        for child in list.stub_children_of_type::<PsiNode<RsNode>>(db) {
            let separator = if first { "" } else { ", " };
            if let Some(parameter) = child.cast::<RsLifetimeParameter>() {
                sb.push_str(separator);
                sb.push_str(&parameter.name(db).unwrap_or_default());
                if let Some(bounds) = lifetime_parameter_bounds(db, &parameter) {
                    append_lifetime_bounds(self, db, sb, &bounds);
                }
            } else if let Some(parameter) = child.cast::<RsTypeParameter>() {
                sb.push_str(separator);
                sb.push_str(&parameter.name(db).unwrap_or_default());
                if let Some(bounds) = parameter.type_param_bounds(db) {
                    append_type_param_bounds(self, db, sb, &bounds);
                }
                if let Some(default_value) = parameter.type_reference(db) {
                    sb.push_str(" = ");
                    self.append_type_reference(db, sb, &default_value);
                }
            } else if let Some(parameter) = child.cast::<RsConstParameter>() {
                sb.push_str(separator);
                sb.push_str("const ");
                sb.push_str(parameter.name(db).as_deref().unwrap_or("_"));
                if let Some(type_) = parameter.type_reference(db) {
                    sb.push_str(": ");
                    self.append_type_reference(db, sb, &type_);
                }
                if let Some(default_value) = parameter.expr(db) {
                    sb.push_str(" = ");
                    self.append_const_expr(db, sb, &default_value, None);
                }
            } else {
                continue;
            }
            first = false;
        }
        sb.push('>');
    }

    fn append_value_parameter_list(
        &self,
        db: &RoverDb,
        sb: &mut String,
        list: &PsiNode<RsValueParameterList>,
    ) {
        sb.push('(');
        let value_parameters = list.value_parameter_list(db);
        if let Some(self_parameter) = list.self_parameter(db) {
            self.append_self_parameter(db, sb, &self_parameter);
            if !value_parameters.is_empty() {
                sb.push_str(", ");
            }
        }
        for (i, parameter) in value_parameters.iter().enumerate() {
            if i > 0 {
                sb.push_str(", ");
            }
            sb.push_str(parameter.pat_text(db).as_deref().unwrap_or("_"));
            sb.push_str(": ");
            match parameter.type_reference(db) {
                Some(type_reference) => self.append_type_reference(db, sb, &type_reference),
                None => sb.push_str("()"),
            }
        }
        sb.push(')');
    }

    fn append_self_parameter(
        &self,
        db: &RoverDb,
        sb: &mut String,
        self_parameter: &PsiNode<RsSelfParameter>,
    ) {
        if let Some(type_reference) = self_parameter.type_reference(db) {
            sb.push_str("self: ");
            self.append_type_reference(db, sb, &type_reference);
            return;
        }
        if RsSelfParameterExt::is_ref(self_parameter, db) {
            sb.push('&');
            if self.render_lifetimes()
                && let Some(lifetime) = self_parameter.lifetime(db)
            {
                self.append_lifetime(db, sb, &lifetime);
                sb.push(' ');
            }
            if RsSelfParameterExt::mutability(self_parameter, db).is_mut() {
                sb.push_str("mut ");
            }
        }
        sb.push_str("self");
    }

    fn append_type_reference(
        &self,
        db: &RoverDb,
        sb: &mut String,
        type_: &PsiNode<RsTypeReference>,
    ) {
        base_append_type_reference(self, db, sb, type_);
    }

    fn append_lifetime(&self, db: &RoverDb, sb: &mut String, lifetime: &PsiNode<RsLifetime>) {
        sb.push_str(&lifetime.reference_name(db).unwrap_or_default());
    }

    fn append_path(&self, db: &RoverDb, sb: &mut String, path: &PsiNode<RsPath>) {
        self.append_path_without_args(db, sb, path);
        append_path_args(self, db, sb, path);
    }

    fn append_path_without_args(&self, db: &RoverDb, sb: &mut String, path: &PsiNode<RsPath>) {
        base_append_path_without_args(self, db, sb, path);
    }

    fn append_type_qual(&self, db: &RoverDb, sb: &mut String, type_qual: &PsiNode<RsTypeQual>) {
        sb.push('<');
        if let Some(type_reference) = type_qual.type_reference(db) {
            self.append_type_reference(db, sb, &type_reference);
        }
        if let Some(trait_ref) = type_qual.trait_ref(db) {
            sb.push_str(" as ");
            if let Some(path) = trait_ref.path(db) {
                self.append_path(db, sb, &path);
            }
        }
        sb.push('>');
        sb.push_str("::");
    }

    fn append_ret_type(
        &self,
        db: &RoverDb,
        sb: &mut String,
        ret_type: Option<&PsiNode<RsRetType>>,
    ) {
        if let Some(ret_type_ref) = ret_type.and_then(|it| it.type_reference(db)) {
            sb.push_str(" -> ");
            self.append_type_reference(db, sb, &ret_type_ref);
        }
    }

    fn append_value_parameter_list_types(
        &self,
        db: &RoverDb,
        sb: &mut String,
        list: &[PsiNode<RsValueParameter>],
    ) {
        sb.push('(');
        for (i, parameter) in list.iter().enumerate() {
            if i > 0 {
                sb.push_str(", ");
            }
            if let Some(type_reference) = parameter.type_reference(db) {
                self.append_type_reference(db, sb, &type_reference);
            }
        }
        sb.push(')');
    }

    /// Renders a constant expression. `expected_ty` defaults to the inferred type of `expr`.
    fn append_const_expr(
        &self,
        db: &RoverDb,
        sb: &mut String,
        expr: &PsiNode<RsExpr>,
        _expected_ty: Option<&Ty>,
    ) {
        if let Some(expr) = expr.cast::<RsPathExpr>() {
            if let Some(path) = expr.path(db) {
                self.append_path(db, sb, &path);
            }
        } else if let Some(expr) = expr.cast::<RsLitExpr>() {
            self.append_lit_expr(db, sb, &expr);
        } else if let Some(expr) = expr.cast::<RsBlockExpr>() {
            self.append_block_expr(db, sb, &expr);
        } else if let Some(expr) = expr.cast::<RsUnaryExpr>() {
            self.append_unary_expr(db, sb, &expr);
        } else if let Some(expr) = expr.cast::<RsBinaryExpr>() {
            self.append_binary_expr(db, sb, &expr);
        } else {
            sb.push_str("{}");
        }
    }

    fn append_lit_expr(&self, db: &RoverDb, sb: &mut String, expr: &PsiNode<RsLitExpr>) {
        match expr.stub_kind(db) {
            Some(RsStubLiteralKind::Boolean(value)) => {
                sb.push_str(if value { "true" } else { "false" });
            }
            Some(RsStubLiteralKind::Integer {
                value: Some(value), ..
            }) => {
                sb.push_str(&value.to_string());
            }
            Some(RsStubLiteralKind::Float {
                value: Some(value), ..
            }) => {
                push_jvm_double(sb, value);
            }
            Some(RsStubLiteralKind::Char { value, is_byte }) => {
                if is_byte {
                    sb.push('b');
                }
                sb.push('\'');
                escape_rust_into(value.as_deref().unwrap_or_default(), sb, true);
                sb.push('\'');
            }
            Some(RsStubLiteralKind::String {
                value,
                is_byte,
                is_c_str,
            }) => {
                if is_byte {
                    sb.push('b');
                } else if is_c_str {
                    sb.push('c');
                }
                sb.push('"');
                escape_rust_into(value.as_deref().unwrap_or_default(), sb, true);
                sb.push('"');
            }
            Some(RsStubLiteralKind::Integer { .. } | RsStubLiteralKind::Float { .. }) | None => {}
        }
    }

    fn append_block_expr(&self, db: &RoverDb, sb: &mut String, expr: &PsiNode<RsBlockExpr>) {
        let tail_expr = expr
            .block(db)
            .and_then(|block| block.expanded_tail_expr(db));
        if expr.is_try(db) {
            sb.push_str("try ");
        }
        if RsBlockExprExt::is_unsafe(expr, db) {
            sb.push_str("unsafe ");
        }
        if RsBlockExprExt::is_async(expr, db) {
            sb.push_str("async ");
        }
        if RsBlockExprExt::is_const(expr, db) {
            sb.push_str("const ");
        }
        match tail_expr {
            None => sb.push_str("{}"),
            Some(tail_expr) => {
                sb.push_str("{ ");
                self.append_const_expr(db, sb, &tail_expr, None);
                sb.push_str(" }");
            }
        }
    }

    fn append_unary_expr(&self, db: &RoverDb, sb: &mut String, expr: &PsiNode<RsUnaryExpr>) {
        let sign = match expr.operator_type(db) {
            UnaryOperator::Ref => "&",
            UnaryOperator::RefMut => "&mut ",
            UnaryOperator::Deref => "*",
            UnaryOperator::Minus => "-",
            UnaryOperator::Not => "!",
            UnaryOperator::Box => "box ",
            UnaryOperator::RawRefConst => "&raw const ",
            UnaryOperator::RawRefMut => "&raw mut ",
        };
        sb.push_str(sign);
        if let Some(inner_expr) = expr.expr(db) {
            self.append_const_expr(db, sb, &inner_expr, None);
        }
    }

    fn append_binary_expr(&self, db: &RoverDb, sb: &mut String, expr: &PsiNode<RsBinaryExpr>) {
        let sign = match expr.operator_type(db) {
            BinaryOperator::Arithmetic(op) => op.sign(),
            BinaryOperator::Assignment(AssignmentOp::ArithmeticAssignment(op)) => op.sign(),
            BinaryOperator::Assignment(AssignmentOp::Eq) => "=",
            BinaryOperator::Bool(BoolOp::Comparison(op)) => op.sign(),
            BinaryOperator::Bool(BoolOp::Equality(op)) => op.sign(),
            BinaryOperator::Bool(BoolOp::Logic(LogicOp::And)) => "&&",
            BinaryOperator::Bool(BoolOp::Logic(LogicOp::Or)) => "||",
        };
        if let Some(left) = expr.left(db) {
            self.append_const_expr(db, sb, &left, None);
        }
        sb.push(' ');
        sb.push_str(sign);
        sb.push(' ');
        if let Some(right) = expr.right(db) {
            self.append_const_expr(db, sb, &right, None);
        }
    }
}

fn base_append_type_reference<R: PsiRenderer + ?Sized>(
    renderer: &R,
    db: &RoverDb,
    sb: &mut String,
    type_: &PsiNode<RsTypeReference>,
) {
    if let Some(type_) = type_.cast::<RsParenType>() {
        sb.push('(');
        if let Some(inner) = type_.type_reference(db) {
            renderer.append_type_reference(db, sb, &inner);
        }
        sb.push(')');
    } else if let Some(type_) = type_.cast::<RsTupleType>() {
        let types = type_.type_reference_list(db);
        sb.push('(');
        for (i, type_) in types.iter().enumerate() {
            if i > 0 {
                sb.push_str(", ");
            }
            renderer.append_type_reference(db, sb, type_);
        }
        if types.len() == 1 {
            sb.push(',');
        }
        sb.push(')');
    } else if type_.cast::<RsUnitType>().is_some() {
        sb.push_str("()");
    } else if type_.cast::<RsNeverType>().is_some() {
        sb.push('!');
    } else if type_.cast::<RsInferType>().is_some() {
        sb.push('_');
    } else if let Some(type_) = type_.cast::<RsPathType>() {
        if let Some(path) = type_.path(db) {
            renderer.append_path(db, sb, &path);
        }
    } else if let Some(type_) = type_.cast::<RsRefLikeType>() {
        if type_.is_pointer(db) {
            sb.push_str(if RsRefLikeTypeExt::mutability(&type_, db).is_mut() {
                "*mut "
            } else {
                "*const "
            });
        } else if RsRefLikeTypeExt::is_ref(&type_, db) {
            sb.push('&');
            if renderer.render_lifetimes()
                && let Some(lifetime) = type_.lifetime(db)
            {
                renderer.append_lifetime(db, sb, &lifetime);
                sb.push(' ');
            }
            if RsRefLikeTypeExt::mutability(&type_, db).is_mut() {
                sb.push_str("mut ");
            }
        }
        if let Some(inner) = type_.type_reference(db) {
            renderer.append_type_reference(db, sb, &inner);
        }
    } else if let Some(type_) = type_.cast::<RsArrayType>() {
        sb.push('[');
        if let Some(inner) = type_.type_reference(db) {
            renderer.append_type_reference(db, sb, &inner);
        }
        if !type_.is_slice(db) {
            sb.push_str("; ");
            match type_.expr(db) {
                Some(array_size_expr) => renderer.append_const_expr(
                    db,
                    sb,
                    &array_size_expr,
                    Some(&Ty::integer(TyInteger::USize)),
                ),
                None => sb.push_str("{}"),
            }
        }
        sb.push(']');
    } else if let Some(type_) = type_.cast::<RsFnPointerType>() {
        if RsFnPointerTypeExt::is_unsafe(&type_, db) {
            sb.push_str("unsafe ");
        }
        if RsFnPointerTypeExt::is_extern(&type_, db) {
            sb.push_str("extern ");
            if let Some(abi_name) = type_.abi_name(db) {
                sb.push('"');
                sb.push_str(&abi_name);
                sb.push_str("\" ");
            }
        }
        sb.push_str("fn");
        renderer.append_value_parameter_list_types(db, sb, &type_.value_parameters(db));
        renderer.append_ret_type(db, sb, type_.ret_type(db).as_ref());
    } else if let Some(type_) = type_.cast::<RsTraitType>() {
        sb.push_str(if type_.is_impl(db) { "impl " } else { "dyn " });
        for (i, polybound) in type_.polybound_list(db).iter().enumerate() {
            if i > 0 {
                sb.push_str(" + ");
            }
            append_polybound(renderer, db, sb, polybound);
        }
    } else if let Some(type_) = type_.cast::<RsMacroType>()
        && let Some(macro_call) = type_.macro_call(db)
    {
        if let Some(path) = macro_call.path(db) {
            renderer.append_path(db, sb, &path);
        }
        sb.push_str("!(");
        if let Some(macro_body) = macro_call.macro_body(db) {
            sb.push_str(&macro_body);
        }
        sb.push(')');
    }
}

fn base_append_path_without_args<R: PsiRenderer + ?Sized>(
    renderer: &R,
    db: &RoverDb,
    sb: &mut String,
    path: &PsiNode<RsPath>,
) {
    if !renderer.short_paths()
        && let Some(qualifier) = path.path(db)
    {
        renderer.append_path(db, sb, &qualifier);
    }
    if let Some(type_qual) = path.type_qual(db) {
        renderer.append_type_qual(db, sb, &type_qual);
    }
    if RsPathExt::has_colon_colon(path, db) {
        sb.push_str("::");
    }
    sb.push_str(&RsReferenceElementBase::reference_name(path, db).unwrap_or_default());
}

fn append_where_pred<R: PsiRenderer + ?Sized>(
    renderer: &R,
    db: &RoverDb,
    sb: &mut String,
    pred: &PsiNode<RsWherePred>,
) {
    if let Some(lifetime) = pred.lifetime(db) {
        sb.push_str(&lifetime.name(db).unwrap_or_default());
        if let Some(bounds) = pred.syntax_node(db).lifetime_param_bounds() {
            append_lifetime_bounds(renderer, db, sb, &PsiNode::new(bounds));
        }
    } else if let Some(type_) = pred.type_reference(db) {
        if renderer.render_lifetimes()
            && let Some(for_lifetimes) = pred.for_lifetimes(db)
        {
            append_for_lifetimes(renderer, db, sb, &for_lifetimes);
        }
        renderer.append_type_reference(db, sb, &type_);
        if let Some(type_param_bounds) = pred.type_param_bounds(db) {
            append_type_param_bounds(renderer, db, sb, &type_param_bounds);
        }
    }
}

fn append_where_clause<R: PsiRenderer + ?Sized>(
    renderer: &R,
    db: &RoverDb,
    sb: &mut String,
    where_clause: &PsiNode<RsWhereClause>,
) {
    sb.push_str(" where ");
    for (i, pred) in where_clause.where_pred_list(db).iter().enumerate() {
        if i > 0 {
            sb.push_str(", ");
        }
        append_where_pred(renderer, db, sb, pred);
    }
}

fn append_type_param_bounds<R: PsiRenderer + ?Sized>(
    renderer: &R,
    db: &RoverDb,
    sb: &mut String,
    bounds: &PsiNode<RsTypeParamBounds>,
) {
    sb.push_str(": ");
    for (i, polybound) in bounds.polybound_list(db).iter().enumerate() {
        if i > 0 {
            sb.push_str(" + ");
        }
        append_polybound(renderer, db, sb, polybound);
    }
}

/// The bounds of a lifetime parameter; they are not stubbed.
fn lifetime_parameter_bounds(
    db: &RoverDb,
    parameter: &PsiNode<RsLifetimeParameter>,
) -> Option<PsiNode<RsLifetimeParamBounds>> {
    parameter
        .syntax_node(db)
        .lifetime_param_bounds()
        .map(PsiNode::new)
}

fn append_lifetime_bounds<R: PsiRenderer + ?Sized>(
    _renderer: &R,
    db: &RoverDb,
    sb: &mut String,
    bounds: &PsiNode<RsLifetimeParamBounds>,
) {
    sb.push_str(": ");
    for (i, lifetime) in bounds.syntax_node(db).lifetime_list().enumerate() {
        if i > 0 {
            sb.push_str(" + ");
        }
        sb.push_str(&PsiNode::new(lifetime).name(db).unwrap_or_default());
    }
}

fn append_polybound<R: PsiRenderer + ?Sized>(
    renderer: &R,
    db: &RoverDb,
    sb: &mut String,
    poly_bound: &PsiNode<RsPolybound>,
) {
    if renderer.render_lifetimes()
        && let Some(for_lifetimes) = poly_bound.for_lifetimes(db)
    {
        append_for_lifetimes(renderer, db, sb, &for_lifetimes);
    }
    if poly_bound.has_q(db) {
        sb.push('?');
    }
    let Some(bound) = poly_bound.bound(db) else {
        return;
    };
    match bound.lifetime(db) {
        Some(lifetime) if renderer.render_lifetimes() => {
            sb.push_str(&lifetime.reference_name(db).unwrap_or_default());
        }
        _ => {
            if let Some(path) = bound.trait_ref(db).and_then(|it| it.path(db)) {
                renderer.append_path(db, sb, &path);
            }
        }
    }
}

fn append_for_lifetimes<R: PsiRenderer + ?Sized>(
    _renderer: &R,
    db: &RoverDb,
    sb: &mut String,
    for_lifetimes: &PsiNode<RsForLifetimes>,
) {
    sb.push_str("for<");
    for (i, parameter) in for_lifetimes.lifetime_parameter_list(db).iter().enumerate() {
        if i > 0 {
            sb.push_str(", ");
        }
        sb.push_str(parameter.name(db).as_deref().unwrap_or("'_"));
    }
    sb.push_str("> ");
}

fn append_path_args<R: PsiRenderer + ?Sized>(
    renderer: &R,
    db: &RoverDb,
    sb: &mut String,
    path: &PsiNode<RsPath>,
) {
    if let Some(in_angles) = path.type_argument_list(db) {
        let lifetime_arguments = in_angles.lifetime_list(db);
        let type_arguments = in_angles.type_reference_list(db);
        let const_arguments = in_angles.expr_list(db);
        let assoc_type_bindings = in_angles.assoc_type_binding_list(db);

        let has_lifetimes = renderer.render_lifetimes() && !lifetime_arguments.is_empty();
        let has_type_references = !type_arguments.is_empty();
        let has_const_arguments = !const_arguments.is_empty();
        let has_assoc_type_bindings = !assoc_type_bindings.is_empty();

        if !(has_lifetimes || has_type_references || has_const_arguments || has_assoc_type_bindings)
        {
            return;
        }
        sb.push('<');
        if has_lifetimes {
            for (i, lifetime) in lifetime_arguments.iter().enumerate() {
                if i > 0 {
                    sb.push_str(", ");
                }
                renderer.append_lifetime(db, sb, lifetime);
            }
            if has_type_references || has_const_arguments || has_assoc_type_bindings {
                sb.push_str(", ");
            }
        }
        if has_type_references {
            for (i, type_) in type_arguments.iter().enumerate() {
                if i > 0 {
                    sb.push_str(", ");
                }
                renderer.append_type_reference(db, sb, type_);
            }
            if has_const_arguments || has_assoc_type_bindings {
                sb.push_str(", ");
            }
        }
        if has_const_arguments {
            for (i, expr) in const_arguments.iter().enumerate() {
                if i > 0 {
                    sb.push_str(", ");
                }
                renderer.append_const_expr(db, sb, expr, None);
            }
            if has_assoc_type_bindings {
                sb.push_str(", ");
            }
        }
        for (i, binding) in assoc_type_bindings.iter().enumerate() {
            if i > 0 {
                sb.push_str(", ");
            }
            if let Some(path) = binding.path(db) {
                renderer.append_path(db, sb, &path);
            }
            sb.push('=');
            if let Some(type_reference) = binding.type_reference(db) {
                renderer.append_type_reference(db, sb, &type_reference);
            }
        }
        sb.push('>');
    } else if let Some(fn_sugar) = path.value_parameter_list(db) {
        renderer.append_value_parameter_list_types(db, sb, &fn_sugar.value_parameter_list(db));
        renderer.append_ret_type(db, sb, path.ret_type(db).as_ref());
    }
}

/// Appends `value` formatted like the JVM's `Double.toString`.
fn push_jvm_double(sb: &mut String, value: f64) {
    if value.is_nan() {
        sb.push_str("NaN");
    } else if value.is_infinite() {
        sb.push_str(if value > 0.0 { "Infinity" } else { "-Infinity" });
    } else if value == 0.0 || (1e-3..1e7).contains(&value.abs()) {
        let text = value.to_string();
        sb.push_str(&text);
        if !text.contains('.') {
            sb.push_str(".0");
        }
    } else {
        let text = format!("{value:e}");
        let (mantissa, exponent) = text.split_once('e').unwrap_or((&text, "0"));
        sb.push_str(mantissa);
        if !mantissa.contains('.') {
            sb.push_str(".0");
        }
        sb.push('E');
        sb.push_str(exponent);
    }
}

/// The plain renderer: prints elements as they are written.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsPsiRenderer {
    options: PsiRenderingOptions,
}

impl RsPsiRenderer {
    pub fn new(options: PsiRenderingOptions) -> RsPsiRenderer {
        RsPsiRenderer { options }
    }
}

impl PsiRenderer for RsPsiRenderer {
    fn options(&self) -> &PsiRenderingOptions {
        &self.options
    }
}

/// Replaces type parameters, lifetimes and const parameters by their values in `subst`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeSubstitutingPsiRenderer {
    options: PsiRenderingOptions,
    subst: Substitution,
}

impl TypeSubstitutingPsiRenderer {
    pub fn new(options: PsiRenderingOptions, subst: Substitution) -> TypeSubstitutingPsiRenderer {
        TypeSubstitutingPsiRenderer { options, subst }
    }
}

impl PsiRenderer for TypeSubstitutingPsiRenderer {
    fn options(&self) -> &PsiRenderingOptions {
        &self.options
    }

    fn append_type_reference(
        &self,
        db: &RoverDb,
        sb: &mut String,
        type_: &PsiNode<RsTypeReference>,
    ) {
        if self.subst.is_empty() {
            return base_append_type_reference(self, db, sb, type_);
        }
        let ty = type_.raw_type(db);
        if let TyKind::TypeParameter(parameter) = ty.kind()
            && self.subst.get_ty_type_parameter(parameter).is_some()
        {
            sb.push_str(&ty.substitute(&self.subst).render_insertion_safe(
                db,
                None,
                usize::MAX,
                &FxHashSet::default(),
                true,
                true,
                true,
                true,
            ));
        } else {
            base_append_type_reference(self, db, sb, type_);
        }
    }

    fn append_lifetime(&self, db: &RoverDb, sb: &mut String, lifetime: &PsiNode<RsLifetime>) {
        let substituted = if self.subst.is_empty() {
            None
        } else if let Region::ReEarlyBound(resolved) = lifetime.resolve(db) {
            self.subst.get_re_early_bound(&resolved)
        } else {
            None
        };
        match substituted {
            Some(Region::ReEarlyBound(substituted)) => {
                sb.push_str(&substituted.parameter.name(db).unwrap_or_default());
            }
            _ => sb.push_str(&lifetime.reference_name(db).unwrap_or_default()),
        }
    }

    fn append_const_expr(
        &self,
        db: &RoverDb,
        sb: &mut String,
        expr: &PsiNode<RsExpr>,
        expected_ty: Option<&Ty>,
    ) {
        let expected_ty = match expected_ty {
            Some(ty) => ty.clone(),
            None => expr.type_(db),
        };
        let const_ = expr
            .evaluate(db, &expected_ty, Some(&PathExprResolver::default()))
            .substitute(&self.subst);
        match const_.kind() {
            ConstKind::Value(value) => sb.push_str(&value.to_string()),
            ConstKind::ConstParameter(parameter) => {
                let wrap_parameter_in_braces = expr
                    .parent(db)
                    .is_some_and(|parent| parent.kind() == SyntaxKind::TYPE_ARGUMENT_LIST);
                if wrap_parameter_in_braces {
                    sb.push_str("{ ");
                }
                sb.push_str(
                    parameter
                        .parameter
                        .name(db)
                        .as_deref()
                        .unwrap_or("<unknown>"),
                );
                if wrap_parameter_in_braces {
                    sb.push_str(" }");
                }
            }
            _ => sb.push_str("{}"),
        }
    }
}

/// Replaces generic parameters by the PSI elements they are bound to in `substitutions`.
pub struct PsiSubstitutingPsiRenderer {
    options: PsiRenderingOptions,
    substitutions: Vec<RsPsiSubstitution>,
}

impl PsiSubstitutingPsiRenderer {
    pub fn new(
        options: PsiRenderingOptions,
        substitutions: Vec<RsPsiSubstitution>,
    ) -> PsiSubstitutingPsiRenderer {
        PsiSubstitutingPsiRenderer {
            options,
            substitutions,
        }
    }

    /// The lifetime bound to `lifetime` by the first substitution that binds it.
    fn region_subst(
        &self,
        _db: &RoverDb,
        lifetime: Option<&PsiNode<RsLifetimeParameter>>,
    ) -> Option<PsiNode<RsLifetime>> {
        let lifetime = lifetime?;
        match self
            .substitutions
            .iter()
            .find_map(|it| it.region_subst.get(lifetime))?
        {
            Value::Present(value) => Some(value.clone()),
            _ => None,
        }
    }

    /// The expression or type reference bound to `const_` (explicitly or by default) by the
    /// first substitution that binds it.
    fn const_subst(
        &self,
        _db: &RoverDb,
        const_: Option<&PsiNode<RsConstParameter>>,
    ) -> Option<AnyRsElement> {
        let const_ = const_?;
        match self
            .substitutions
            .iter()
            .find_map(|it| it.const_subst.get(const_))?
        {
            Value::Present(value) => Some(value.clone()),
            Value::DefaultValue(value) => AnyRsElement::from_psi_node(value.upcast()),
            Value::RequiredAbsent | Value::OptionalAbsent => None,
        }
    }

    /// The type reference bound to `type_` in angle brackets or by default by the first
    /// substitution that binds it.
    fn type_subst(
        &self,
        _db: &RoverDb,
        type_: Option<&PsiNode<RsTypeParameter>>,
    ) -> Option<PsiNode<RsTypeReference>> {
        let type_ = type_?;
        match self
            .substitutions
            .iter()
            .find_map(|it| it.type_subst.get(type_))?
        {
            Value::Present(TypeValue::InAngles(value)) => Some(value.clone()),
            Value::DefaultValue(default) => Some(default.value.clone()),
            Value::Present(TypeValue::FnSugar(_))
            | Value::RequiredAbsent
            | Value::OptionalAbsent => None,
        }
    }
}

impl PsiRenderer for PsiSubstitutingPsiRenderer {
    fn options(&self) -> &PsiRenderingOptions {
        &self.options
    }

    fn append_path_without_args(&self, db: &RoverDb, sb: &mut String, path: &PsiNode<RsPath>) {
        psi_substituting_append_path_without_args(self, self, db, sb, path);
    }

    fn append_lifetime(&self, db: &RoverDb, sb: &mut String, lifetime: &PsiNode<RsLifetime>) {
        let substituted = lifetime
            .reference(db)
            .and_then(|reference| reference.resolve(db))
            .and_then(|resolved| resolved.cast::<PsiNode<RsLifetimeParameter>>())
            .and_then(|resolved| self.region_subst(db, Some(&resolved)));
        match substituted {
            Some(substituted) => sb.push_str(&substituted.name(db).unwrap_or_default()),
            None => sb.push_str(&lifetime.reference_name(db).unwrap_or_default()),
        }
    }
}

fn psi_substituting_append_path_without_args<R: PsiRenderer + ?Sized>(
    renderer: &R,
    substituting: &PsiSubstitutingPsiRenderer,
    db: &RoverDb,
    sb: &mut String,
    path: &PsiNode<RsPath>,
) {
    let resolved = path
        .reference(db)
        .and_then(|reference| reference.resolve(db));
    let replaced = if let Some(parameter) = resolved
        .as_ref()
        .and_then(|it| it.cast::<PsiNode<RsTypeParameter>>())
    {
        match substituting.type_subst(db, Some(&parameter)) {
            Some(type_) => {
                append_type_reference_in_path_context(renderer, db, sb, &type_, path);
                true
            }
            None => false,
        }
    } else if let Some(parameter) = resolved
        .as_ref()
        .and_then(|it| it.cast::<PsiNode<RsConstParameter>>())
    {
        match substituting.const_subst(db, Some(&parameter)) {
            Some(value) => {
                if let Some(expr) = value.cast::<PsiNode<RsExpr>>() {
                    renderer.append_const_expr(db, sb, &expr, None);
                } else if let Some(type_) = value.cast::<PsiNode<RsTypeReference>>() {
                    append_type_reference_in_path_context(renderer, db, sb, &type_, path);
                }
                true
            }
            None => false,
        }
    } else {
        false
    };
    if !replaced {
        base_append_path_without_args(renderer, db, sb, path);
    }
}

fn append_type_reference_in_path_context<R: PsiRenderer + ?Sized>(
    renderer: &R,
    db: &RoverDb,
    sb: &mut String,
    type_: &PsiNode<RsTypeReference>,
    path: &PsiNode<RsPath>,
) {
    let in_path = path
        .context(db)
        .is_some_and(|context| context.kind() == SyntaxKind::PATH);
    if type_.kind() != SyntaxKind::PATH_TYPE && in_path {
        sb.push('<');
        base_append_type_reference(renderer, db, sb, type_);
        sb.push('>');
    } else {
        base_append_type_reference(renderer, db, sb, type_);
    }
}

/// A [`PsiSubstitutingPsiRenderer`] that renders paths relative to `context` and collects the
/// items that have to be imported there for the rendered text to resolve.
pub struct ImportingPsiRenderer {
    base: PsiSubstitutingPsiRenderer,
    context: AnyRsElement,
    import_context: Option<ImportContext>,
    visible_names: OnceCell<RefCell<VisibleNames>>,
    items_to_import: RefCell<Vec<ImportCandidate>>,
}

#[derive(Debug, Default)]
struct VisibleNames {
    name_to_element: FxHashMap<(SmolStr, Namespace), AnyRsElement>,
    element_to_name: FxHashMap<AnyRsElement, SmolStr>,
}

impl ImportingPsiRenderer {
    pub fn new(
        db: &RoverDb,
        options: PsiRenderingOptions,
        substitutions: Vec<RsPsiSubstitution>,
        context: AnyRsElement,
    ) -> ImportingPsiRenderer {
        let import_context =
            ImportContext::from_rs_element(db, &context, ImportContextType::Other, None);
        ImportingPsiRenderer {
            base: PsiSubstitutingPsiRenderer::new(options, substitutions),
            context,
            import_context,
            visible_names: OnceCell::new(),
            items_to_import: RefCell::new(Vec::new()),
        }
    }

    pub fn items_to_import(&self) -> Ref<'_, [ImportCandidate]> {
        Ref::map(self.items_to_import.borrow(), Vec::as_slice)
    }

    fn visible_names(&self, db: &RoverDb) -> &RefCell<VisibleNames> {
        self.visible_names.get_or_init(|| {
            let mut names = VisibleNames::default();
            {
                let mut processor = create_processor(|entry: AnyScopeEntry| {
                    let Some(element) = AnyRsNamedElement::from_psi_node(entry.element().psi())
                    else {
                        return;
                    };
                    let element = AnyRsElement::from(element);
                    let name = SmolStr::new(entry.name());
                    for namespace in entry.namespaces().namespaces() {
                        names
                            .name_to_element
                            .insert((name.clone(), namespace), element.clone());
                        if name != "_" && !names.element_to_name.contains_key(&element) {
                            names.element_to_name.insert(element.clone(), name.clone());
                        }
                    }
                });
                process_nested_scopes_upwards(db, &self.context, TYPES_N_VALUES, &mut processor);
            }
            RefCell::new(names)
        })
    }

    fn try_simplify_path(
        &self,
        db: &RoverDb,
        origin_path: &PsiNode<RsPath>,
        qualified_path: &str,
    ) -> Option<String> {
        let parent = origin_path.parent(db);
        let new_path = RsCodeFragmentFactory::new(db).create_path(
            qualified_path,
            &self.context,
            PathParsingMode::Type,
            origin_path.allowed_namespaces(db, false, parent.as_ref()),
        )?;

        let segments_reversed: Vec<PsiNode<RsPath>> =
            iter::successors(Some(new_path), |it| it.path(db)).collect();

        let visible_names = self.visible_names(db).borrow();
        let mut simplified_segment_count = 1;
        let mut first_segment_name = None;
        for segment in segments_reversed.iter().skip(1) {
            let resolved = segment.reference(db)?.resolve(db)?;
            simplified_segment_count += 1;
            first_segment_name = visible_names.element_to_name.get(&resolved).cloned();
            if first_segment_name.is_some() {
                break;
            }
        }

        let first_segment_name = first_segment_name?;
        if simplified_segment_count >= segments_reversed.len() {
            return None;
        }
        let mut result = format!("{first_segment_name}::");
        let tail = segments_reversed[..simplified_segment_count - 1]
            .iter()
            .rev()
            .map(|it| {
                RsReferenceElementBase::reference_name(it, db)
                    .unwrap_or_default()
                    .to_string()
            })
            .collect::<Vec<_>>()
            .join("::");
        result.push_str(&tail);
        Some(result)
    }

    /// Appends the path to `resolved` if it should be rendered relative to the context,
    /// importing it when needed. Returns `false` if the path should be rendered as written.
    fn append_importable_path(
        &self,
        db: &RoverDb,
        sb: &mut String,
        path: &PsiNode<RsPath>,
        path_reference_name: &SmolStr,
    ) -> bool {
        let resolved = path
            .reference(db)
            .and_then(|reference| reference.resolve(db));
        let try_import_path = resolved.as_ref().is_none_or(|resolved| {
            let kind = resolved.raw_kind();
            !matches!(
                resolved.kind(),
                SyntaxKind::TYPE_PARAMETER | SyntaxKind::CONST_PARAMETER
            ) && AnyRsAbstractable::from_psi_node(resolved.psi())
                .is_none_or(|it| !it.owner(db).is_impl_or_trait())
                && !AnyRsMacroDefinitionBase::can_cast(kind)
                && !AnyRsMod::can_cast(kind)
        });
        if !try_import_path {
            return false;
        }
        let Some(resolved) = resolved else {
            return false;
        };
        let Some(qualified) = AnyRsQualifiedNamedElement::from_psi_node(resolved.psi()) else {
            return false;
        };

        let visible_element_name = self
            .visible_names(db)
            .borrow()
            .element_to_name
            .get(&resolved)
            .cloned();
        if let Some(visible_element_name) = visible_element_name {
            sb.push_str(&visible_element_name);
            return true;
        }

        let import_candidate = self.import_context.as_ref().and_then(|context| {
            ImportCandidatesCollector::find_import_candidate(db, context, &qualified)
        });
        let Some(import_candidate) = import_candidate else {
            let resolved_crate = qualified.containing_crate(db);
            if resolved_crate.is_fake() || resolved_crate == self.context.containing_crate(db) {
                sb.push_str("crate");
            } else {
                sb.push_str(&resolved_crate.norm_name());
            }
            sb.push_str(&qualified.crate_relative_path(db).unwrap_or_default());
            return true;
        };

        let ns = match path.parent(db) {
            Some(parent) if RsExpr::can_cast(parent.raw_kind()) => Namespace::Values,
            _ => Namespace::Types,
        };
        let element_in_scope_with_same_name = self
            .visible_names(db)
            .borrow()
            .name_to_element
            .get(&(path_reference_name.clone(), ns))
            .cloned();
        let is_name_conflict =
            element_in_scope_with_same_name.is_some_and(|element| element != resolved);
        if is_name_conflict {
            let qualified_path = import_candidate.info.use_path();
            match self.try_simplify_path(db, path, qualified_path) {
                Some(simplified) => sb.push_str(&simplified),
                None => sb.push_str(qualified_path),
            }
        } else {
            self.items_to_import.borrow_mut().push(import_candidate);
            let namespaces = AnyRsNamedElement::from_psi_node(resolved.psi())
                .map(|it| it.namespaces(db))
                .unwrap_or_default();
            let mut visible_names = self.visible_names(db).borrow_mut();
            visible_names
                .element_to_name
                .insert(resolved.clone(), path_reference_name.clone());
            for namespace in namespaces.namespaces() {
                visible_names
                    .name_to_element
                    .insert((path_reference_name.clone(), namespace), resolved.clone());
            }
            sb.push_str(path_reference_name);
        }
        true
    }
}

impl PsiRenderer for ImportingPsiRenderer {
    fn options(&self) -> &PsiRenderingOptions {
        self.base.options()
    }

    fn append_path_without_args(&self, db: &RoverDb, sb: &mut String, path: &PsiNode<RsPath>) {
        let parent_kind = path.parent(db).map(|parent| parent.kind());
        let try_import_path = parent_kind != Some(SyntaxKind::PATH)
            && parent_kind != Some(SyntaxKind::ASSOC_TYPE_BINDING)
            && TyPrimitive::from_path(db, path, true, None).is_none()
            && {
                let base_path = path.base_path(db);
                RsReferenceElementBase::reference_name(&base_path, db).as_deref() != Some("Self")
                    && base_path.type_qual(db).is_none()
            };
        if try_import_path
            && let Some(path_reference_name) = RsReferenceElementBase::reference_name(path, db)
            && self.append_importable_path(db, sb, path, &path_reference_name)
        {
            return;
        }
        psi_substituting_append_path_without_args(self, &self.base, db, sb, path);
    }

    fn append_lifetime(&self, db: &RoverDb, sb: &mut String, lifetime: &PsiNode<RsLifetime>) {
        self.base.append_lifetime(db, sb, lifetime);
    }
}

#[cfg(test)]
mod tests {
    use super::push_jvm_double;

    fn jvm_double(value: f64) -> String {
        let mut sb = String::new();
        push_jvm_double(&mut sb, value);
        sb
    }

    #[test]
    fn formats_doubles_like_the_jvm() {
        assert_eq!(jvm_double(1.0), "1.0");
        assert_eq!(jvm_double(0.0), "0.0");
        assert_eq!(jvm_double(-0.0), "-0.0");
        assert_eq!(jvm_double(1.5), "1.5");
        assert_eq!(jvm_double(0.001), "0.001");
        assert_eq!(jvm_double(1e7), "1.0E7");
        assert_eq!(jvm_double(1.25e-5), "1.25E-5");
        assert_eq!(jvm_double(f64::NAN), "NaN");
        assert_eq!(jvm_double(f64::NEG_INFINITY), "-Infinity");
    }
}
