//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/dfa/MemoryCategorization.kt

use std::sync::Arc;

use rover_syntax::generated::nodes::{
    RsDotExpr, RsExpr, RsIndexExpr, RsParenExpr, RsPat, RsPatBinding, RsPathExpr, RsUnaryExpr,
};
use smol_str::SmolStr;

use crate::psi::element::{AnyRsElement, PsiNode};
use crate::resolve::ImplLookup;
use crate::types::infer::{Adjustment, RsInferenceData};
use crate::types::regions::region::Region;
use crate::types::ty::{Mutability, Ty};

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
    Pattern,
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

    fn immutability_blame(&self) -> Option<ImmutabilityBlame> {
        todo!()
    }

    pub fn is_mutable(&self) -> bool {
        self.mutability_category.is_mutable()
    }

    fn aliasability(&self) -> Aliasability {
        todo!()
    }
}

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
        todo!()
    }

    fn process_expr_adjusted_with(
        &self,
        expr: &PsiNode<RsExpr>,
        adjustments: &mut impl Iterator<Item = Adjustment>,
    ) -> Cmt {
        todo!()
    }

    fn process_expr_unadjusted(&self, expr: &PsiNode<RsExpr>) -> Cmt {
        todo!()
    }

    fn process_unary_expr(&self, unary_expr: &PsiNode<RsUnaryExpr>) -> Cmt {
        todo!()
    }

    fn process_dot_expr(&self, dot_expr: &PsiNode<RsDotExpr>) -> Cmt {
        todo!()
    }

    fn process_index_expr(&self, index_expr: &PsiNode<RsIndexExpr>) -> Cmt {
        todo!()
    }

    // rustc's cat_overloaded_place
    fn process_overloaded_place(&self, expr: &PsiNode<RsExpr>, base: &PsiNode<RsExpr>) -> Cmt {
        todo!()
    }

    fn process_path_expr(&self, path_expr: &PsiNode<RsPathExpr>) -> Cmt {
        todo!()
    }

    fn process_paren_expr(&self, paren_expr: &PsiNode<RsParenExpr>) -> Cmt {
        todo!()
    }

    fn process_deref(&self, expr: &PsiNode<RsExpr>, base_cmt: Cmt) -> Cmt {
        todo!()
    }

    // `rvalue_promotable_map` is needed to distinguish rvalues with static region and rvalue with
    // temporary region, so now all rvalues have static region
    fn process_rvalue_rs_expr(&self, expr: &PsiNode<RsExpr>, ty: Ty) -> Cmt {
        todo!()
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

    pub fn walk_pat(
        &self,
        cmt: &Cmt,
        pat: &PsiNode<RsPat>,
        callback: &mut dyn FnMut(&Cmt, &PsiNode<RsPat>, &PsiNode<RsPatBinding>),
    ) {
        todo!()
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

    fn cmt_of_slice_element(&self, element: AnyRsElement, base_cmt: Cmt) -> Cmt {
        let mutability_category = base_cmt.mutability_category.inherit();
        let ty = base_cmt.ty.clone();
        Cmt::new(
            element,
            Some(Categorization::Interior(Interior {
                cmt: Arc::new(base_cmt),
                kind: InteriorKind::Pattern,
            })),
            mutability_category,
            ty,
        )
    }
}
