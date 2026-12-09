//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/presentation/RsPsiRenderer.kt

use std::cell::{OnceCell, Ref, RefCell};

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{
    RsBinaryExpr, RsBlockExpr, RsConstParameter, RsExpr, RsForLifetimes, RsFunction, RsLifetime,
    RsLifetimeParamBounds, RsLifetimeParameter, RsLitExpr, RsPath, RsPolybound, RsRetType,
    RsSelfParameter, RsTraitRef, RsTypeAlias, RsTypeParamBounds, RsTypeParameter,
    RsTypeParameterList, RsTypeQual, RsTypeReference, RsUnaryExpr, RsValueParameter,
    RsValueParameterList, RsWhereClause, RsWherePred,
};
use rustc_hash::FxHashMap;
use smol_str::SmolStr;

use crate::import::{ImportCandidate, ImportContext};
use crate::psi::element::{AnyRsElement, PsiNode};
use crate::resolve::scope_entry::Namespace;
use crate::types::RsPsiSubstitution;
use crate::types::substitution::Substitution;
use crate::types::ty::Ty;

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
        todo!()
    }

    fn append_type_alias_signature(
        &self,
        db: &RoverDb,
        sb: &mut String,
        ta: &PsiNode<RsTypeAlias>,
        render_bounds: bool,
    ) {
        todo!()
    }

    fn append_type_parameter_list(
        &self,
        db: &RoverDb,
        sb: &mut String,
        list: &PsiNode<RsTypeParameterList>,
    ) {
        todo!()
    }

    fn append_value_parameter_list(
        &self,
        db: &RoverDb,
        sb: &mut String,
        list: &PsiNode<RsValueParameterList>,
    ) {
        todo!()
    }

    fn append_self_parameter(
        &self,
        db: &RoverDb,
        sb: &mut String,
        self_parameter: &PsiNode<RsSelfParameter>,
    ) {
        todo!()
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
        todo!()
    }

    fn append_path(&self, db: &RoverDb, sb: &mut String, path: &PsiNode<RsPath>) {
        self.append_path_without_args(db, sb, path);
        append_path_args(self, db, sb, path);
    }

    fn append_path_without_args(&self, db: &RoverDb, sb: &mut String, path: &PsiNode<RsPath>) {
        base_append_path_without_args(self, db, sb, path);
    }

    fn append_type_qual(&self, db: &RoverDb, sb: &mut String, type_qual: &PsiNode<RsTypeQual>) {
        todo!()
    }

    fn append_ret_type(
        &self,
        db: &RoverDb,
        sb: &mut String,
        ret_type: Option<&PsiNode<RsRetType>>,
    ) {
        todo!()
    }

    fn append_value_parameter_list_types(
        &self,
        db: &RoverDb,
        sb: &mut String,
        list: &[PsiNode<RsValueParameter>],
    ) {
        todo!()
    }

    /// Renders a constant expression. `expected_ty` defaults to the inferred type of `expr`.
    fn append_const_expr(
        &self,
        db: &RoverDb,
        sb: &mut String,
        expr: &PsiNode<RsExpr>,
        expected_ty: Option<&Ty>,
    ) {
        todo!()
    }

    fn append_lit_expr(&self, db: &RoverDb, sb: &mut String, expr: &PsiNode<RsLitExpr>) {
        todo!()
    }

    fn append_block_expr(&self, db: &RoverDb, sb: &mut String, expr: &PsiNode<RsBlockExpr>) {
        todo!()
    }

    fn append_unary_expr(&self, db: &RoverDb, sb: &mut String, expr: &PsiNode<RsUnaryExpr>) {
        todo!()
    }

    fn append_binary_expr(&self, db: &RoverDb, sb: &mut String, expr: &PsiNode<RsBinaryExpr>) {
        todo!()
    }
}

fn base_append_type_reference<R: PsiRenderer + ?Sized>(
    renderer: &R,
    db: &RoverDb,
    sb: &mut String,
    type_: &PsiNode<RsTypeReference>,
) {
    todo!()
}

fn base_append_path_without_args<R: PsiRenderer + ?Sized>(
    renderer: &R,
    db: &RoverDb,
    sb: &mut String,
    path: &PsiNode<RsPath>,
) {
    todo!()
}

fn append_where_pred<R: PsiRenderer + ?Sized>(
    renderer: &R,
    db: &RoverDb,
    sb: &mut String,
    pred: &PsiNode<RsWherePred>,
) {
    todo!()
}

fn append_where_clause<R: PsiRenderer + ?Sized>(
    renderer: &R,
    db: &RoverDb,
    sb: &mut String,
    where_clause: &PsiNode<RsWhereClause>,
) {
    todo!()
}

fn append_type_param_bounds<R: PsiRenderer + ?Sized>(
    renderer: &R,
    db: &RoverDb,
    sb: &mut String,
    bounds: &PsiNode<RsTypeParamBounds>,
) {
    todo!()
}

fn append_lifetime_bounds<R: PsiRenderer + ?Sized>(
    renderer: &R,
    db: &RoverDb,
    sb: &mut String,
    bounds: &PsiNode<RsLifetimeParamBounds>,
) {
    todo!()
}

fn append_polybound<R: PsiRenderer + ?Sized>(
    renderer: &R,
    db: &RoverDb,
    sb: &mut String,
    poly_bound: &PsiNode<RsPolybound>,
) {
    todo!()
}

fn append_for_lifetimes<R: PsiRenderer + ?Sized>(
    renderer: &R,
    db: &RoverDb,
    sb: &mut String,
    for_lifetimes: &PsiNode<RsForLifetimes>,
) {
    todo!()
}

fn append_path_args<R: PsiRenderer + ?Sized>(
    renderer: &R,
    db: &RoverDb,
    sb: &mut String,
    path: &PsiNode<RsPath>,
) {
    todo!()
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
        todo!()
    }

    fn append_lifetime(&self, db: &RoverDb, sb: &mut String, lifetime: &PsiNode<RsLifetime>) {
        todo!()
    }

    fn append_const_expr(
        &self,
        db: &RoverDb,
        sb: &mut String,
        expr: &PsiNode<RsExpr>,
        expected_ty: Option<&Ty>,
    ) {
        todo!()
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
        db: &RoverDb,
        lifetime: Option<&PsiNode<RsLifetimeParameter>>,
    ) -> Option<PsiNode<RsLifetime>> {
        todo!()
    }

    /// The expression or type reference bound to `const_` (explicitly or by default) by the
    /// first substitution that binds it.
    fn const_subst(
        &self,
        db: &RoverDb,
        const_: Option<&PsiNode<RsConstParameter>>,
    ) -> Option<AnyRsElement> {
        todo!()
    }

    /// The type reference bound to `type_` in angle brackets or by default by the first
    /// substitution that binds it.
    fn type_subst(
        &self,
        db: &RoverDb,
        type_: Option<&PsiNode<RsTypeParameter>>,
    ) -> Option<PsiNode<RsTypeReference>> {
        todo!()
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
        todo!()
    }
}

fn psi_substituting_append_path_without_args<R: PsiRenderer + ?Sized>(
    renderer: &R,
    substituting: &PsiSubstitutingPsiRenderer,
    db: &RoverDb,
    sb: &mut String,
    path: &PsiNode<RsPath>,
) {
    todo!()
}

fn append_type_reference_in_path_context<R: PsiRenderer + ?Sized>(
    renderer: &R,
    db: &RoverDb,
    sb: &mut String,
    type_: &PsiNode<RsTypeReference>,
    path: &PsiNode<RsPath>,
) {
    todo!()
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
        todo!()
    }

    pub fn items_to_import(&self) -> Ref<'_, [ImportCandidate]> {
        Ref::map(self.items_to_import.borrow(), Vec::as_slice)
    }

    fn visible_names(&self, db: &RoverDb) -> &RefCell<VisibleNames> {
        todo!()
    }

    fn try_simplify_path(
        &self,
        db: &RoverDb,
        origin_path: &PsiNode<RsPath>,
        qualified_path: &str,
    ) -> Option<String> {
        todo!()
    }
}

impl PsiRenderer for ImportingPsiRenderer {
    fn options(&self) -> &PsiRenderingOptions {
        self.base.options()
    }

    fn append_path_without_args(&self, db: &RoverDb, sb: &mut String, path: &PsiNode<RsPath>) {
        todo!()
    }

    fn append_lifetime(&self, db: &RoverDb, sb: &mut String, lifetime: &PsiNode<RsLifetime>) {
        self.base.append_lifetime(db, sb, lifetime);
    }
}
