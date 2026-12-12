//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/dfa/MemoryCategorization.kt

use std::sync::Arc;

use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{
    RsDotExpr, RsExpr, RsIndexExpr, RsParenExpr, RsPat, RsPatBinding, RsPathExpr, RsUnaryExpr,
};
use smol_str::SmolStr;

use crate::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode};
use crate::psi::ext::{
    RsConstantExt, RsElementExt, RsIndexExprExt, RsPatBindingExt, RsReferenceElement,
    RsReferenceElementBase, RsSelfParameterExt, RsUnaryExprExt,
};
use crate::resolve::ImplLookup;
use crate::types::infer::{Adjustment, AdjustmentKind, RsInferenceData};
use crate::types::regions::region::Region;
use crate::types::ty::{Mutability, Ty, TyKind, TyReference};

/// [`Categorization`] is a subset of the full expression forms.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Categorization {
    /// Temporary value
    Rvalue { region: Region },
    /// Static value
    StaticItem,
    /// Local variable
    Local { declaration: AnyRsElement },
    /// Dereference of a pointer
    Deref {
        cmt: Arc<Cmt>,
        pointer_kind: PointerKind,
    },
    /// Something reachable from the base without a pointer dereference (e.g. field)
    Interior(Interior),
    /// Selects a particular enum variant (if enum has more than one variant)
    Downcast {
        cmt: Arc<Cmt>,
        element: AnyRsElement,
    },
}

impl Categorization {
    /// For a [`Categorization::Deref`], the innermost dereferenced value; `None` for any other
    /// category.
    pub fn unwrap_derefs(&self) -> Option<Arc<Cmt>> {
        let Categorization::Deref { cmt, .. } = self else {
            return None;
        };
        match &cmt.category {
            Some(category @ Categorization::Deref { .. }) => category.unwrap_derefs(),
            _ => Some(cmt.clone()),
        }
    }
}

/// Something reachable from the base without a pointer dereference.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Interior {
    pub cmt: Arc<Cmt>,
    pub kind: InteriorKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum InteriorKind {
    /// e.g. `s.field`
    Field { name: Option<SmolStr> },
    /// e.g. `arr[0]`
    Index,
    /// e.g. `fn foo([_, a, _, _]: [A; 4]) { ... }`
    Pattern(SlicePosition),
}

/// The part of an array or a slice that a subpattern of a slice pattern matches. Different
/// positions never overlap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SlicePosition {
    FromStart(usize),
    FromEnd(usize),
    /// The rest `..` of the pattern.
    Subslice,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BorrowKind {
    ImmutableBorrow,
    MutableBorrow,
}

impl BorrowKind {
    pub fn from(mutability: Mutability) -> BorrowKind {
        match mutability {
            Mutability::Immutable => BorrowKind::ImmutableBorrow,
            Mutability::Mutable => BorrowKind::MutableBorrow,
        }
    }

    pub fn is_compatible(first_kind: BorrowKind, second_kind: BorrowKind) -> bool {
        first_kind == BorrowKind::ImmutableBorrow && second_kind == BorrowKind::ImmutableBorrow
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum PointerKind {
    Unique,
    BorrowedPointer {
        borrow_kind: BorrowKind,
        region: Region,
    },
    UnsafePointer {
        mutability: Mutability,
    },
}

/// Reason why something is immutable
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImmutabilityBlame {
    /// Immutable as immutable variable
    LocalDeref { element: AnyRsElement },
    /// Immutable as dereference of immutable variable
    AdtFieldDeref,
    /// Immutable as interior of immutable
    ImmutableLocal { element: AnyRsElement },
}

/// Borrow checker have to never permit &mut-borrows of aliasable data.
/// "Rules" of aliasability:
/// - Local variables are never aliasable as they are accessible only within the stack frame;
/// - Owned content is aliasable if it is found in an aliasable location;
/// - `&T` is aliasable, and hence can only be borrowed immutably;
/// - `&mut T` is aliasable if `T` is aliasable
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Aliasability {
    FreelyAliasable { reason: AliasableReason },
    NonAliasable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AliasableReason {
    Borrowed,
    Static,
    StaticMut,
}

/// Mutability of the expression address
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MutabilityCategory {
    /// Any immutable
    Immutable,
    /// Directly declared as mutable
    Declared,
    /// Inherited from the fact that owner is mutable
    Inherited,
}

impl MutabilityCategory {
    pub fn from_mutability(mutability: Mutability) -> MutabilityCategory {
        match mutability {
            Mutability::Immutable => MutabilityCategory::Immutable,
            Mutability::Mutable => MutabilityCategory::Declared,
        }
    }

    pub fn from_borrow_kind(borrow_kind: BorrowKind) -> MutabilityCategory {
        match borrow_kind {
            BorrowKind::ImmutableBorrow => MutabilityCategory::Immutable,
            BorrowKind::MutableBorrow => MutabilityCategory::Declared,
        }
    }

    pub fn from_mutability_category(
        base_mut: MutabilityCategory,
        pointer_kind: &PointerKind,
    ) -> MutabilityCategory {
        match pointer_kind {
            PointerKind::Unique => base_mut.inherit(),
            PointerKind::BorrowedPointer { borrow_kind, .. } => {
                MutabilityCategory::from_borrow_kind(*borrow_kind)
            }
            PointerKind::UnsafePointer { mutability } => {
                MutabilityCategory::from_mutability(*mutability)
            }
        }
    }

    pub fn inherit(self) -> MutabilityCategory {
        match self {
            MutabilityCategory::Immutable => MutabilityCategory::Immutable,
            MutabilityCategory::Declared | MutabilityCategory::Inherited => {
                MutabilityCategory::Inherited
            }
        }
    }

    pub fn is_mutable(self) -> bool {
        self != MutabilityCategory::Immutable
    }
}

/// [`Cmt`]: Category, MutabilityCategory, and Type
///
/// Imagine a routine Address(Expr) that evaluates an expression and returns an
/// address where the result is to be found.  If Expr is a place, then this
/// is the address of the place.  If Expr is an rvalue, this is the address of
/// some temporary spot in memory where the result is stored.
///
/// `element`: Expr
/// `category`: kind of Expr
/// `mutability_category`: mutability of Address(Expr)
/// `ty`: the type of data found at Address(Expr)
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Cmt {
    pub element: AnyRsElement,
    pub category: Option<Categorization>,
    pub mutability_category: MutabilityCategory,
    pub ty: Ty,
}

impl Cmt {
    pub fn new(
        element: AnyRsElement,
        category: Option<Categorization>,
        mutability_category: MutabilityCategory,
        ty: Ty,
    ) -> Cmt {
        Cmt {
            element,
            category,
            mutability_category,
            ty,
        }
    }

    #[allow(dead_code)]
    fn immutability_blame(&self) -> Option<ImmutabilityBlame> {
        match self.category.as_ref()? {
            Categorization::Deref { cmt, pointer_kind } => match pointer_kind {
                // try to figure out where the immutable reference came from
                PointerKind::BorrowedPointer {
                    borrow_kind: BorrowKind::ImmutableBorrow,
                    ..
                } => match &cmt.category {
                    Some(Categorization::Local { declaration }) => {
                        Some(ImmutabilityBlame::LocalDeref {
                            element: declaration.clone(),
                        })
                    }
                    Some(Categorization::Interior(_)) => Some(ImmutabilityBlame::AdtFieldDeref),
                    _ => None,
                },
                PointerKind::UnsafePointer { .. } => None,
                _ => cmt.immutability_blame(),
            },
            Categorization::Local { declaration } => Some(ImmutabilityBlame::ImmutableLocal {
                element: declaration.clone(),
            }),
            Categorization::Interior(interior) => interior.cmt.immutability_blame(),
            Categorization::Downcast { cmt, .. } => cmt.immutability_blame(),
            _ => None,
        }
    }

    pub fn is_mutable(&self) -> bool {
        self.mutability_category.is_mutable()
    }

    #[allow(dead_code)]
    fn aliasability(&self) -> Aliasability {
        match self.category.as_ref() {
            Some(Categorization::Deref {
                cmt,
                pointer_kind: PointerKind::BorrowedPointer { borrow_kind, .. },
            }) => match borrow_kind {
                BorrowKind::MutableBorrow => cmt.aliasability(),
                BorrowKind::ImmutableBorrow => Aliasability::FreelyAliasable {
                    reason: AliasableReason::Borrowed,
                },
            },
            Some(Categorization::StaticItem) => Aliasability::FreelyAliasable {
                reason: if self.is_mutable() {
                    AliasableReason::StaticMut
                } else {
                    AliasableReason::Static
                },
            },
            Some(Categorization::Interior(interior)) => interior.cmt.aliasability(),
            Some(Categorization::Downcast { cmt, .. }) => cmt.aliasability(),
            _ => Aliasability::NonAliasable,
        }
    }
}

/// Receives the categorization of every binding visited by a pattern walk.
pub type PatBindingCallback<'a> = dyn FnMut(&Cmt, &PsiNode<RsPat>, &PsiNode<RsPatBinding>) + 'a;

pub struct MemoryCategorizationContext<'a, 'db> {
    pub lookup: &'a ImplLookup<'db>,
    pub inference: &'a dyn RsInferenceData,
}

impl<'a, 'db> MemoryCategorizationContext<'a, 'db> {
    pub fn new(
        lookup: &'a ImplLookup<'db>,
        inference: &'a dyn RsInferenceData,
    ) -> MemoryCategorizationContext<'a, 'db> {
        MemoryCategorizationContext { lookup, inference }
    }

    pub fn process_expr(&self, expr: &PsiNode<RsExpr>) -> Cmt {
        let adjustments = self.inference.get_expr_adjustments(&element_of(expr));
        self.process_expr_adjusted_with(expr, &mut adjustments.into_iter().rev())
    }

    fn process_expr_adjusted_with(
        &self,
        expr: &PsiNode<RsExpr>,
        adjustments: &mut impl Iterator<Item = Adjustment>,
    ) -> Cmt {
        let Some(adjustment) = adjustments.next() else {
            return self.process_expr_unadjusted(expr);
        };
        match adjustment.kind {
            AdjustmentKind::Deref { overloaded } => {
                let cmt = match overloaded {
                    Some(mutability) => {
                        let reference = TyReference::new(adjustment.target, mutability);
                        self.process_rvalue_rs_expr(expr, Ty::from(reference))
                    }
                    None => self.process_expr_adjusted_with(expr, adjustments),
                };
                self.process_deref(expr, cmt)
            }
            AdjustmentKind::BorrowReference { .. } => {
                let target = adjustment.target;
                let unadjusted_cmt = self.process_expr_unadjusted(expr);
                let is_mut_borrow =
                    matches!(target.kind(), TyKind::Reference(it) if it.mutability.is_mut());
                if is_mut_borrow && !unadjusted_cmt.is_mutable() {
                    // ignore inconsistent adjustment
                    unadjusted_cmt
                } else {
                    self.process_rvalue_rs_expr(expr, target)
                }
            }
            _ => self.process_rvalue_rs_expr(expr, adjustment.target),
        }
    }

    fn process_expr_unadjusted(&self, expr: &PsiNode<RsExpr>) -> Cmt {
        let db = self.lookup.db();
        match expr.syntax_node(db) {
            RsExpr::UnaryExpr(it) => self.process_unary_expr(&PsiNode::new(it)),
            RsExpr::DotExpr(it) => self.process_dot_expr(&PsiNode::new(it)),
            RsExpr::IndexExpr(it) => self.process_index_expr(&PsiNode::new(it)),
            RsExpr::PathExpr(it) => self.process_path_expr(&PsiNode::new(it)),
            RsExpr::ParenExpr(it) => self.process_paren_expr(&PsiNode::new(it)),
            _ => self.process_rvalue(expr),
        }
    }

    fn process_unary_expr(&self, unary_expr: &PsiNode<RsUnaryExpr>) -> Cmt {
        let db = self.lookup.db();
        let expr = expr_of(unary_expr);
        if !unary_expr.is_dereference(db) {
            return self.process_rvalue(&expr);
        }
        let Some(base) = unary_expr.expr(db) else {
            return Cmt::new(
                element_of(unary_expr),
                None,
                MutabilityCategory::from_mutability(Mutability::DEFAULT_MUTABILITY),
                self.inference.get_expr_type(&expr),
            );
        };
        if self.inference.is_overloaded_operator(&expr) {
            self.process_overloaded_place(&expr, &base)
        } else {
            let base_cmt = self.process_expr(&base);
            self.process_deref(&expr, base_cmt)
        }
    }

    fn process_dot_expr(&self, dot_expr: &PsiNode<RsDotExpr>) -> Cmt {
        let db = self.lookup.db();
        let expr = expr_of(dot_expr);
        let ast = dot_expr.syntax_node(db);
        if ast.method_call().is_some() {
            return self.process_rvalue(&expr);
        }
        let ty = self.inference.get_expr_type(&expr);
        let Some(base) = dot_expr.expr(db) else {
            return Cmt::new(
                element_of(dot_expr),
                None,
                MutabilityCategory::from_mutability(Mutability::DEFAULT_MUTABILITY),
                ty,
            );
        };
        let base_cmt = self.process_expr(&base);
        let field_name = ast.field_lookup().and_then(|lookup| {
            lookup
                .identifier()
                .or_else(|| lookup.integer_literal())
                .map(|token| SmolStr::new(token.text()))
        });
        self.cmt_of_field(element_of(dot_expr), base_cmt, field_name, ty)
    }

    fn process_index_expr(&self, index_expr: &PsiNode<RsIndexExpr>) -> Cmt {
        let db = self.lookup.db();
        let expr = expr_of(index_expr);
        let container = index_expr.container_expr(db);
        if self.inference.is_overloaded_operator(&expr) {
            return self.process_overloaded_place(&expr, &container);
        }
        let ty = self.inference.get_expr_type(&expr);
        let base_cmt = self.process_expr(&container);
        let mutability_category = base_cmt.mutability_category.inherit();
        Cmt::new(
            element_of(index_expr),
            Some(Categorization::Interior(Interior {
                cmt: Arc::new(base_cmt),
                kind: InteriorKind::Index,
            })),
            mutability_category,
            ty,
        )
    }

    // rustc's cat_overloaded_place
    fn process_overloaded_place(&self, expr: &PsiNode<RsExpr>, base: &PsiNode<RsExpr>) -> Cmt {
        let place_ty = self.inference.get_expr_type(expr);
        let base_ty = self.inference.get_expr_type_adjusted(base);
        let TyKind::Reference(base_ref) = base_ty.kind() else {
            return Cmt::new(
                element_of(expr),
                None,
                MutabilityCategory::from_mutability(Mutability::DEFAULT_MUTABILITY),
                place_ty,
            );
        };
        let ref_ty = Ty::from(TyReference {
            referenced: place_ty,
            mutability: base_ref.mutability,
            region: base_ref.region.clone(),
            aliased_by: None,
        });
        let cmt = self.process_rvalue_rs_expr(expr, ref_ty);
        self.process_deref(expr, cmt)
    }

    fn process_path_expr(&self, path_expr: &PsiNode<RsPathExpr>) -> Cmt {
        let db = self.lookup.db();
        let expr = expr_of(path_expr);
        let element = element_of(path_expr);
        let ty = self.inference.get_expr_type(&expr);
        let mut resolved = self.inference.get_resolved_path(path_expr);
        let declaration = match (resolved.pop(), resolved.is_empty()) {
            (Some(path), true) => path.element(),
            _ => {
                return Cmt::new(
                    element,
                    None,
                    MutabilityCategory::from_mutability(Mutability::DEFAULT_MUTABILITY),
                    ty,
                );
            }
        };
        match &declaration {
            AnyRsElement::Constant(constant) => {
                if !constant.is_const(db) {
                    Cmt::new(
                        element,
                        Some(Categorization::StaticItem),
                        MutabilityCategory::from_mutability(constant.mutability(db)),
                        ty,
                    )
                } else {
                    self.process_rvalue(&expr)
                }
            }
            AnyRsElement::EnumVariant(_)
            | AnyRsElement::StructItem(_)
            | AnyRsElement::Function(_) => self.process_rvalue(&expr),
            AnyRsElement::PatBinding(binding) => Cmt::new(
                element,
                Some(Categorization::Local {
                    declaration: declaration.clone(),
                }),
                MutabilityCategory::from_mutability(binding.mutability(db)),
                ty,
            ),
            AnyRsElement::SelfParameter(parameter) => Cmt::new(
                element,
                Some(Categorization::Local {
                    declaration: declaration.clone(),
                }),
                MutabilityCategory::from_mutability(parameter.mutability(db)),
                ty,
            ),
            _ => Cmt::new(
                element,
                None,
                MutabilityCategory::from_mutability(Mutability::DEFAULT_MUTABILITY),
                ty,
            ),
        }
    }

    fn process_paren_expr(&self, paren_expr: &PsiNode<RsParenExpr>) -> Cmt {
        match paren_expr.expr(self.lookup.db()) {
            Some(wrapped) => self.process_expr(&wrapped),
            None => self.process_rvalue(&expr_of(paren_expr)),
        }
    }

    fn process_deref(&self, expr: &PsiNode<RsExpr>, base_cmt: Cmt) -> Cmt {
        let base_type = base_cmt.ty.clone();
        let (deref_type, deref_mut) = base_type
            .builtin_deref(self.lookup.db(), Some(self.lookup.items()), true)
            .unwrap_or_else(|| (Ty::unknown(), Mutability::DEFAULT_MUTABILITY));

        let pointer_kind = match base_type.kind() {
            TyKind::Adt(_) => PointerKind::Unique,
            TyKind::Reference(it) => PointerKind::BorrowedPointer {
                borrow_kind: BorrowKind::from(it.mutability),
                region: it.region.clone(),
            },
            TyKind::Pointer(it) => PointerKind::UnsafePointer {
                mutability: it.mutability,
            },
            _ => PointerKind::UnsafePointer {
                mutability: deref_mut,
            },
        };

        let mutability_category = MutabilityCategory::from_mutability_category(
            base_cmt.mutability_category,
            &pointer_kind,
        );
        Cmt::new(
            element_of(expr),
            Some(Categorization::Deref {
                cmt: Arc::new(base_cmt),
                pointer_kind,
            }),
            mutability_category,
            deref_type,
        )
    }

    fn process_rvalue(&self, expr: &PsiNode<RsExpr>) -> Cmt {
        self.process_rvalue_rs_expr(expr, self.inference.get_expr_type(expr))
    }

    // `rvalue_promotable_map` is needed to distinguish rvalues with static region and rvalue with
    // temporary region, so now all rvalues have static region
    fn process_rvalue_rs_expr(&self, expr: &PsiNode<RsExpr>, ty: Ty) -> Cmt {
        self.process_rvalue_rs_element(element_of(expr), Region::ReStatic, ty)
    }

    pub fn process_rvalue_rs_element(
        &self,
        element: AnyRsElement,
        temp_scope: Region,
        ty: Ty,
    ) -> Cmt {
        Cmt::new(
            element,
            Some(Categorization::Rvalue { region: temp_scope }),
            MutabilityCategory::Declared,
            ty,
        )
    }

    pub fn walk_pat(&self, cmt: &Cmt, pat: &PsiNode<RsPat>, callback: &mut PatBindingCallback<'_>) {
        let db = self.lookup.db();
        match pat.syntax_node(db) {
            RsPat::PatIdent(pat_ident) => {
                let Some(binding) = pat_ident.pat_binding().map(PsiNode::new) else {
                    return;
                };
                let resolved = binding
                    .reference(db)
                    .and_then(|reference| reference.resolve(db));
                if !resolved
                    .as_ref()
                    .is_some_and(|element| element.is_constant_like(db))
                {
                    callback(cmt, pat, &binding);
                }
                if !matches!(resolved, Some(AnyRsElement::EnumVariant(_)))
                    && let Some(sub_pat) = pat_ident.pat()
                {
                    self.walk_pat(cmt, &PsiNode::new(sub_pat), callback);
                }
            }

            RsPat::PatTupleStruct(it) => {
                self.walk_tuple_pats(cmt, pat, it.pat_list().collect(), callback)
            }

            RsPat::PatTup(it) => self.walk_tuple_pats(cmt, pat, it.pat_list().collect(), callback),

            RsPat::PatStruct(it) => {
                for pat_field in it.pat_field_list() {
                    if let Some(binding) = pat_field.pat_binding().map(PsiNode::new) {
                        let field_name = binding.reference_name(db);
                        let field_type = self.inference.get_binding_type(db, &binding);
                        let field_cmt =
                            self.cmt_of_field(element_of(pat), cmt.clone(), field_name, field_type);
                        callback(&field_cmt, pat, &binding);
                    } else {
                        let Some(pat_field_full) = pat_field.pat_field_full().map(PsiNode::new)
                        else {
                            continue;
                        };
                        let Some(field_pat) = pat_field_full
                            .syntax_node(db)
                            .pat()
                            .map(PsiNode::<RsPat>::new)
                        else {
                            continue;
                        };
                        let field_name = pat_field_full.reference_name(db);
                        let field_type = self.inference.get_pat_type(&field_pat);
                        let field_cmt =
                            self.cmt_of_field(element_of(pat), cmt.clone(), field_name, field_type);
                        self.walk_pat(&field_cmt, &field_pat, callback);
                    }
                }
            }

            RsPat::OrPat(it) => {
                for alternative in it.pat_list() {
                    self.walk_pat(cmt, &PsiNode::new(alternative), callback);
                }
            }

            RsPat::PatSlice(it) => {
                let sub_pats: Vec<_> = it.pat_list().collect();
                let rest = sub_pats.iter().position(is_rest_pat);
                for (index, sub_pat) in sub_pats.iter().enumerate() {
                    let position = match rest {
                        Some(rest) if index == rest => SlicePosition::Subslice,
                        Some(rest) if index > rest => {
                            SlicePosition::FromEnd(sub_pats.len() - index)
                        }
                        _ => SlicePosition::FromStart(index),
                    };
                    let element_cmt =
                        self.cmt_of_slice_element(element_of(pat), cmt.clone(), position);
                    self.walk_pat(&element_cmt, &PsiNode::new(sub_pat.clone()), callback);
                }
            }

            _ => {}
        }
    }

    fn walk_tuple_pats(
        &self,
        cmt: &Cmt,
        pat: &PsiNode<RsPat>,
        pats: Vec<RsPat>,
        callback: &mut PatBindingCallback<'_>,
    ) {
        let db = self.lookup.db();
        for (index, sub_pat) in pats.into_iter().enumerate() {
            let sub_pat = PsiNode::<RsPat>::new(sub_pat);
            let Some(sub_binding) = sub_pat
                .descendants_of_type::<PsiNode<RsPatBinding>>(db)
                .into_iter()
                .next()
            else {
                continue;
            };
            let sub_type = self.inference.get_binding_type(db, &sub_binding);
            let sub_cmt = self.cmt_of_field(
                element_of(pat),
                cmt.clone(),
                Some(SmolStr::new(index.to_string())),
                sub_type,
            );
            self.walk_pat(&sub_cmt, &sub_pat, callback);
        }
    }

    fn cmt_of_field(
        &self,
        element: AnyRsElement,
        base_cmt: Cmt,
        field_name: Option<SmolStr>,
        field_type: Ty,
    ) -> Cmt {
        let mutability_category = base_cmt.mutability_category.inherit();
        Cmt::new(
            element,
            Some(Categorization::Interior(Interior {
                cmt: Arc::new(base_cmt),
                kind: InteriorKind::Field { name: field_name },
            })),
            mutability_category,
            field_type,
        )
    }

    fn cmt_of_slice_element(
        &self,
        element: AnyRsElement,
        base_cmt: Cmt,
        position: SlicePosition,
    ) -> Cmt {
        let mutability_category = base_cmt.mutability_category.inherit();
        let ty = base_cmt.ty.clone();
        Cmt::new(
            element,
            Some(Categorization::Interior(Interior {
                cmt: Arc::new(base_cmt),
                kind: InteriorKind::Pattern(position),
            })),
            mutability_category,
            ty,
        )
    }
}

/// Whether `pat` is `..` or `name @ ..`.
fn is_rest_pat(pat: &RsPat) -> bool {
    match pat {
        RsPat::PatRest(_) => true,
        RsPat::PatIdent(it) => matches!(it.pat(), Some(RsPat::PatRest(_))),
        _ => false,
    }
}

fn element_of<N: AstNode>(node: &PsiNode<N>) -> AnyRsElement {
    AnyRsElement::from_psi_node(node.upcast())
        .expect("invariant: every Rust PSI element is an AnyRsElement")
}

fn expr_of<N: AstNode>(node: &PsiNode<N>) -> PsiNode<RsExpr> {
    node.cast().expect("invariant: the node is an expression")
}
