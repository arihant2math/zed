//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/ty/Ty.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/Kind.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/ty/TyUnknown.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/ty/TyPlaceholder.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/ty/TyInfer.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/ty/TyTuple.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/ty/TyArray.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/ty/TySlice.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/ty/TyReference.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/ty/TyPointer.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/ty/TyFunctionBase.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/ty/TyFunctionDef.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/ty/TyFunctionPointer.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/ty/TyClosure.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/ty/Unsafety.kt
//!
//! The semantic type representation. A [`Ty`] is an immutable, reference-counted [`TyData`] that
//! carries its [`TypeFlags`] and hash, so cloning, comparing and hashing types is cheap.

use std::fmt;
use std::hash::{BuildHasher, Hash, Hasher};
use std::sync::LazyLock;
use std::sync::atomic::{AtomicU64, Ordering};

use bitflags::bitflags;
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsEnumItem, RsEnumVariant, RsFunction, RsInferType, RsLambdaExpr, RsStructItem, RsTraitItem,
    RsTraitType, RsTypeAlias, RsTypeParameter,
};
use rover_syntax::ptr::NodeKey;
use rustc_hash::{FxBuildHasher, FxHashSet};
use triomphe::Arc;

use crate::psi::completion_utils::original_or_self;
use crate::psi::element::{AnyRsItemElement, FromPsiNode, PsiElement, PsiNode, RsElement, RsNode};
use crate::psi::ext::{RsFieldDecl, RsFieldsOwnerExt};
use crate::resolve::impl_lookup::ImplLookup;
use crate::resolve::known_items::{KnownItems, KnownItemsRsElementExt};
use crate::types::bound_element::BoundElement;
use crate::types::consts::const_::Const;
use crate::types::extensions::ExtensionsRsTypeReferenceExt;
use crate::types::infer::FoldExt;
use crate::types::regions::region::Region;
use crate::types::substitution::Substitution;

bitflags! {
    /// Summary of the kinds of entities a type, region or constant contains.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
    pub struct TypeFlags: u32 {
        const HAS_TY_INFER = 1;
        const HAS_TY_TYPE_PARAMETER = 2;
        const HAS_TY_PROJECTION = 4;
        const HAS_RE_EARLY_BOUND = 8;
        const HAS_CT_INFER = 16;
        const HAS_CT_PARAMETER = 32;
        const HAS_CT_UNEVALUATED = 64;
        const HAS_TY_OPAQUE = 128;
        const HAS_TY_PLACEHOLDER = 256;
    }
}

pub const HAS_TY_INFER_MASK: TypeFlags = TypeFlags::HAS_TY_INFER;
pub const HAS_TY_TYPE_PARAMETER_MASK: TypeFlags = TypeFlags::HAS_TY_TYPE_PARAMETER;
pub const HAS_TY_PROJECTION_MASK: TypeFlags = TypeFlags::HAS_TY_PROJECTION;
pub const HAS_RE_EARLY_BOUND_MASK: TypeFlags = TypeFlags::HAS_RE_EARLY_BOUND;
pub const HAS_CT_INFER_MASK: TypeFlags = TypeFlags::HAS_CT_INFER;
pub const HAS_CT_PARAMETER_MASK: TypeFlags = TypeFlags::HAS_CT_PARAMETER;
pub const HAS_CT_UNEVALUATED_MASK: TypeFlags = TypeFlags::HAS_CT_UNEVALUATED;
pub const HAS_TY_OPAQUE_MASK: TypeFlags = TypeFlags::HAS_TY_OPAQUE;
pub const HAS_TY_PLACEHOLDER_MASK: TypeFlags = TypeFlags::HAS_TY_PLACEHOLDER;

/// An entity in the Rust type system: a type, a lifetime or a constant.
pub trait Kind {
    fn flags(&self) -> TypeFlags;
}

pub fn merge_flags<'a, K: Kind + 'a>(kinds: impl IntoIterator<Item = &'a K>) -> TypeFlags {
    kinds
        .into_iter()
        .fold(TypeFlags::empty(), |acc, kind| acc | kind.flags())
}

pub fn merge_element_flags<E>(element: &BoundElement<E>) -> TypeFlags {
    element.subst.flags() | merge_flags(element.assoc.values())
}

pub fn merge_elements_flags<'a, E: 'a>(
    elements: impl IntoIterator<Item = &'a BoundElement<E>>,
) -> TypeFlags {
    elements
        .into_iter()
        .fold(TypeFlags::empty(), |acc, element| {
            acc | merge_element_flags(element)
        })
}

/// Maps the types, regions and constants inside a foldable value.
pub trait TypeFolder: Sized {
    fn fold_ty(&mut self, ty: Ty) -> Ty {
        ty
    }

    fn fold_region(&mut self, region: Region) -> Region {
        region
    }

    fn fold_const(&mut self, const_: Const) -> Const {
        const_
    }
}

/// Inspects the types, regions and constants inside a visitable value. Returning `true` stops
/// the traversal.
pub trait TypeVisitor: Sized {
    fn visit_ty(&mut self, _ty: &Ty) -> bool {
        false
    }

    fn visit_region(&mut self, _region: &Region) -> bool {
        false
    }

    fn visit_const(&mut self, _const: &Const) -> bool {
        false
    }
}

pub trait TypeVisitable {
    /// Visits `self` with the visitor. For [`Ty`], [`Region`] and [`Const`] this calls the
    /// corresponding visitor method; other values delegate to [`Self::super_visit_with`].
    fn visit_with<V: TypeVisitor>(&self, visitor: &mut V) -> bool {
        self.super_visit_with(visitor)
    }

    /// Visits the inner types (not `self`) with the visitor.
    fn super_visit_with<V: TypeVisitor>(&self, visitor: &mut V) -> bool;

    /// Whether some type, region or constant inside `self` has one of `flags`.
    fn has_type_flags(&self, flags: TypeFlags) -> bool {
        self.visit_with(&mut HasTypeFlagVisitor(flags))
    }
}

/// A value whose inner types can be mapped with a [`TypeFolder`].
///
/// Folding is not deep: `a.fold_with(folder)` calls the folder on `a` itself when `a` is a
/// [`Ty`], [`Region`] or [`Const`], and a folder that wants to go deeper calls
/// [`Self::super_fold_with`] on its argument.
pub trait TypeFoldable: TypeVisitable + Sized {
    fn fold_with<F: TypeFolder>(&self, folder: &mut F) -> Self {
        self.super_fold_with(folder)
    }

    /// Folds the inner types (not `self`) with the folder.
    fn super_fold_with<F: TypeFolder>(&self, folder: &mut F) -> Self;
}

struct HasTypeFlagVisitor(TypeFlags);

impl TypeVisitor for HasTypeFlagVisitor {
    fn visit_ty(&mut self, ty: &Ty) -> bool {
        ty.flags().intersects(self.0)
    }

    fn visit_region(&mut self, region: &Region) -> bool {
        region.flags().intersects(self.0)
    }

    fn visit_const(&mut self, const_: &Const) -> bool {
        const_.flags().intersects(self.0)
    }
}

impl<T: TypeVisitable> TypeVisitable for Vec<T> {
    fn super_visit_with<V: TypeVisitor>(&self, visitor: &mut V) -> bool {
        self.iter().any(|it| it.visit_with(visitor))
    }
}

impl<T: TypeFoldable> TypeFoldable for Vec<T> {
    fn super_fold_with<F: TypeFolder>(&self, folder: &mut F) -> Self {
        self.iter().map(|it| it.fold_with(folder)).collect()
    }
}

impl<T: TypeVisitable> TypeVisitable for Option<T> {
    fn super_visit_with<V: TypeVisitor>(&self, visitor: &mut V) -> bool {
        self.as_ref().is_some_and(|it| it.visit_with(visitor))
    }
}

impl<T: TypeFoldable> TypeFoldable for Option<T> {
    fn super_fold_with<F: TypeFolder>(&self, folder: &mut F) -> Self {
        self.as_ref().map(|it| it.fold_with(folder))
    }
}

impl<T: TypeVisitable> TypeVisitable for Box<T> {
    fn super_visit_with<V: TypeVisitor>(&self, visitor: &mut V) -> bool {
        (**self).visit_with(visitor)
    }
}

impl<T: TypeFoldable> TypeFoldable for Box<T> {
    fn super_fold_with<F: TypeFolder>(&self, folder: &mut F) -> Self {
        Box::new((**self).fold_with(folder))
    }
}

/// The type alias a type was written through, e.g. `type A = i32;` for `A`.
pub type AliasedBy = Option<Box<BoundElement<PsiNode<RsTypeAlias>>>>;

/// A type, like `i32` or `S<Foo, Bar>`, or an unbound constructor `S`.
#[derive(Clone)]
pub struct Ty(Arc<TyData>);

pub struct TyData {
    pub kind: TyKind,
    pub flags: TypeFlags,
    hash: u64,
}

impl Ty {
    pub fn new(kind: TyKind) -> Ty {
        let flags = kind.compute_flags();
        let hash = FxBuildHasher.hash_one(&kind);
        Ty(Arc::new(TyData { kind, flags, hash }))
    }

    pub fn unknown() -> Ty {
        static UNKNOWN: LazyLock<Ty> = LazyLock::new(|| Ty::new(TyKind::Unknown));
        UNKNOWN.clone()
    }

    pub fn never() -> Ty {
        static NEVER: LazyLock<Ty> = LazyLock::new(|| Ty::new(TyKind::Never));
        NEVER.clone()
    }

    pub fn unit() -> Ty {
        static UNIT: LazyLock<Ty> = LazyLock::new(|| Ty::new(TyKind::Unit(None)));
        UNIT.clone()
    }

    pub fn bool() -> Ty {
        static BOOL: LazyLock<Ty> = LazyLock::new(|| Ty::new(TyKind::Bool(None)));
        BOOL.clone()
    }

    pub fn char() -> Ty {
        static CHAR: LazyLock<Ty> = LazyLock::new(|| Ty::new(TyKind::Char(None)));
        CHAR.clone()
    }

    pub fn str() -> Ty {
        static STR: LazyLock<Ty> = LazyLock::new(|| Ty::new(TyKind::Str(None)));
        STR.clone()
    }

    pub fn integer(kind: TyInteger) -> Ty {
        static INTEGERS: LazyLock<Vec<Ty>> = LazyLock::new(|| {
            TyInteger::VALUES
                .iter()
                .map(|&it| Ty::new(TyKind::Integer(it, None)))
                .collect()
        });
        INTEGERS[kind as usize].clone()
    }

    pub fn float(kind: TyFloat) -> Ty {
        static FLOATS: LazyLock<Vec<Ty>> = LazyLock::new(|| {
            TyFloat::VALUES
                .iter()
                .map(|&it| Ty::new(TyKind::Float(it, None)))
                .collect()
        });
        FLOATS[kind as usize].clone()
    }

    pub fn kind(&self) -> &TyKind {
        &self.0.kind
    }

    pub fn data(&self) -> &TyData {
        &self.0
    }

    pub fn flags(&self) -> TypeFlags {
        self.0.flags
    }

    /// Whether both handles point to the same allocation.
    pub fn ptr_eq(&self, other: &Ty) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    pub fn aliased_by(&self) -> Option<&BoundElement<PsiNode<RsTypeAlias>>> {
        let alias = match self.kind() {
            TyKind::Unit(alias)
            | TyKind::Bool(alias)
            | TyKind::Char(alias)
            | TyKind::Str(alias)
            | TyKind::Integer(_, alias)
            | TyKind::Float(_, alias) => alias,
            TyKind::Adt(it) => &it.aliased_by,
            TyKind::Tuple(it) => &it.aliased_by,
            TyKind::Array(it) => &it.aliased_by,
            TyKind::Slice(it) => &it.aliased_by,
            TyKind::Reference(it) => &it.aliased_by,
            TyKind::Pointer(it) => &it.aliased_by,
            TyKind::FunctionDef(it) => &it.aliased_by,
            TyKind::FunctionPointer(it) => &it.aliased_by,
            TyKind::Closure(it) => &it.aliased_by,
            TyKind::TraitObject(it) => &it.aliased_by,
            TyKind::Unknown
            | TyKind::Never
            | TyKind::Anon(_)
            | TyKind::TypeParameter(_)
            | TyKind::Projection(_)
            | TyKind::Infer(_)
            | TyKind::FreshInfer(_)
            | TyKind::Placeholder(_) => return None,
        };
        alias.as_deref()
    }

    /// The same type written through the type alias `aliased_by`. Types that can't be
    /// aliased are returned unchanged.
    pub fn with_alias(&self, aliased_by: BoundElement<PsiNode<RsTypeAlias>>) -> Ty {
        let alias = Some(Box::new(aliased_by));
        let kind = match self.kind() {
            TyKind::Unit(_) => TyKind::Unit(alias),
            TyKind::Bool(_) => TyKind::Bool(alias),
            TyKind::Char(_) => TyKind::Char(alias),
            TyKind::Str(_) => TyKind::Str(alias),
            TyKind::Integer(kind, _) => TyKind::Integer(*kind, alias),
            TyKind::Float(kind, _) => TyKind::Float(*kind, alias),
            TyKind::Adt(it) => TyKind::Adt(TyAdt {
                aliased_by: alias,
                ..it.clone()
            }),
            TyKind::Tuple(it) => TyKind::Tuple(TyTuple {
                aliased_by: alias,
                ..it.clone()
            }),
            TyKind::Array(it) => TyKind::Array(TyArray {
                aliased_by: alias,
                ..it.clone()
            }),
            TyKind::Slice(it) => TyKind::Slice(TySlice {
                aliased_by: alias,
                ..it.clone()
            }),
            TyKind::Reference(it) => TyKind::Reference(TyReference {
                aliased_by: alias,
                ..it.clone()
            }),
            TyKind::Pointer(it) => TyKind::Pointer(TyPointer {
                aliased_by: alias,
                ..it.clone()
            }),
            TyKind::FunctionDef(it) => TyKind::FunctionDef(TyFunctionDef {
                aliased_by: alias,
                ..it.clone()
            }),
            TyKind::FunctionPointer(it) => TyKind::FunctionPointer(TyFunctionPointer {
                aliased_by: alias,
                ..it.clone()
            }),
            TyKind::Closure(it) => TyKind::Closure(TyClosure {
                aliased_by: alias,
                ..it.clone()
            }),
            TyKind::TraitObject(it) => TyKind::TraitObject(TyTraitObject {
                aliased_by: alias,
                ..it.clone()
            }),
            TyKind::Unknown
            | TyKind::Never
            | TyKind::Anon(_)
            | TyKind::TypeParameter(_)
            | TyKind::Projection(_)
            | TyKind::Infer(_)
            | TyKind::FreshInfer(_)
            | TyKind::Placeholder(_) => return self.clone(),
        };
        Ty::new(kind)
    }

    /// Whether the types are the same from the Rust perspective, i.e. equal up to type aliases
    /// and lifetimes:
    ///
    /// ```rust
    /// type A = i32;
    /// fn foo(a: A, b: i32) {
    ///     // Types `A` and `i32` are *equivalent*, but not equal
    /// }
    /// ```
    pub fn is_equivalent_to(&self, other: Option<&Ty>) -> bool {
        other.is_some_and(|other| self.is_equivalent_to_inner(other))
    }

    fn is_equivalent_to_inner(&self, other: &Ty) -> bool {
        if self.ptr_eq(other) {
            return true;
        }
        match (self.kind(), other.kind()) {
            (TyKind::Unit(_), TyKind::Unit(_))
            | (TyKind::Bool(_), TyKind::Bool(_))
            | (TyKind::Char(_), TyKind::Char(_))
            | (TyKind::Str(_), TyKind::Str(_))
            | (TyKind::Never, TyKind::Never) => true,
            (TyKind::Integer(a, _), TyKind::Integer(b, _)) => a == b,
            (TyKind::Float(a, _), TyKind::Float(b, _)) => a == b,
            (TyKind::Adt(a), TyKind::Adt(b)) => {
                a.item == b.item
                    && a.const_arguments == b.const_arguments
                    && all_equivalent(&a.type_arguments, &b.type_arguments)
            }
            (TyKind::Tuple(a), TyKind::Tuple(b)) => all_equivalent(&a.types, &b.types),
            (TyKind::Array(a), TyKind::Array(b)) => {
                a.base.is_equivalent_to_inner(&b.base) && a.const_ == b.const_
            }
            (TyKind::Slice(a), TyKind::Slice(b)) => {
                a.element_type.is_equivalent_to_inner(&b.element_type)
            }
            (TyKind::Reference(a), TyKind::Reference(b)) => {
                a.referenced.is_equivalent_to_inner(&b.referenced) && a.mutability == b.mutability
            }
            (TyKind::Pointer(a), TyKind::Pointer(b)) => {
                a.referenced.is_equivalent_to_inner(&b.referenced) && a.mutability == b.mutability
            }
            (TyKind::FunctionDef(a), TyKind::FunctionDef(b)) => {
                a.def == b.def && a.fn_sig.is_equivalent_to_inner(&b.fn_sig)
            }
            (TyKind::FunctionPointer(a), TyKind::FunctionPointer(b)) => {
                a.fn_sig.is_equivalent_to_inner(&b.fn_sig)
            }
            (TyKind::Closure(a), TyKind::Closure(b)) => {
                a.def == b.def && a.fn_sig.is_equivalent_to_inner(&b.fn_sig)
            }
            (TyKind::TraitObject(a), TyKind::TraitObject(b)) => {
                a.traits.len() == b.traits.len()
                    && a.traits
                        .iter()
                        .zip(&b.traits)
                        .all(|(a, b)| a.is_equivalent_to(b))
            }
            (
                TyKind::Unit(_)
                | TyKind::Bool(_)
                | TyKind::Char(_)
                | TyKind::Str(_)
                | TyKind::Never
                | TyKind::Integer(..)
                | TyKind::Float(..)
                | TyKind::Adt(_)
                | TyKind::Tuple(_)
                | TyKind::Array(_)
                | TyKind::Slice(_)
                | TyKind::Reference(_)
                | TyKind::Pointer(_)
                | TyKind::FunctionDef(_)
                | TyKind::FunctionPointer(_)
                | TyKind::Closure(_)
                | TyKind::TraitObject(_),
                _,
            ) => false,
            _ => self == other,
        }
    }

    /// Walks `self` and all types reachable from it in depth-first pre-order.
    pub fn walk(&self) -> TypeIterator {
        TypeIterator::new(self.clone())
    }

    pub fn is_self(&self) -> bool {
        matches!(
            self.kind(),
            TyKind::TypeParameter(TyTypeParameter {
                parameter: TypeParameter::Self_,
                ..
            })
        )
    }

    pub fn is_unknown(&self) -> bool {
        matches!(self.kind(), TyKind::Unknown)
    }

    pub fn is_never(&self) -> bool {
        matches!(self.kind(), TyKind::Never)
    }

    pub fn is_unit(&self) -> bool {
        matches!(self.kind(), TyKind::Unit(_))
    }

    pub fn is_primitive(&self) -> bool {
        matches!(
            self.kind(),
            TyKind::Never
                | TyKind::Unit(_)
                | TyKind::Bool(_)
                | TyKind::Char(_)
                | TyKind::Str(_)
                | TyKind::Integer(..)
                | TyKind::Float(..)
        )
    }

    pub fn is_numeric(&self) -> bool {
        matches!(self.kind(), TyKind::Integer(..) | TyKind::Float(..))
    }

    pub fn is_integral(&self) -> bool {
        matches!(
            self.kind(),
            TyKind::Integer(..) | TyKind::Infer(TyInfer::IntVar(_))
        )
    }

    pub fn is_float(&self) -> bool {
        matches!(
            self.kind(),
            TyKind::Float(..) | TyKind::Infer(TyInfer::FloatVar(_))
        )
    }

    pub fn is_scalar(&self) -> bool {
        self.is_integral()
            || self.is_float()
            || matches!(
                self.kind(),
                TyKind::Bool(_)
                    | TyKind::Char(_)
                    | TyKind::FunctionDef(_)
                    | TyKind::FunctionPointer(_)
                    | TyKind::Pointer(_)
            )
    }

    pub fn builtin_index(&self) -> Option<Ty> {
        match self.kind() {
            TyKind::Array(it) => Some(it.base.clone()),
            TyKind::Slice(it) => Some(it.element_type.clone()),
            _ => None,
        }
    }

    pub fn strip_references(&self) -> Ty {
        let mut ty = self;
        while let TyKind::Reference(it) = ty.kind() {
            ty = &it.referenced;
        }
        ty.clone()
    }

    /// Bindings between formal type parameters and actual type arguments.
    pub fn type_parameter_values(&self, db: &RoverDb) -> Substitution {
        match self.kind() {
            TyKind::Adt(it) => it.type_parameter_values(db),
            TyKind::TraitObject(it) => it.type_parameter_values(),
            TyKind::Projection(it) => it.type_parameter_values().clone(),
            _ => Substitution::empty(),
        }
    }

    pub fn get_type_parameter(&self, db: &RoverDb, name: &str) -> Option<TyTypeParameter> {
        self.type_parameter_values(db)
            .type_parameter_by_name(db, name)
            .cloned()
    }

    /// The type `self` dereferences to without an overloaded `Deref` impl, with the mutability
    /// of the place. Raw pointers are only dereferenced when `explicit` is set.
    pub fn builtin_deref(
        &self,
        db: &RoverDb,
        items: Option<&KnownItems>,
        explicit: bool,
    ) -> Option<(Ty, Mutability)> {
        match self.kind() {
            TyKind::Adt(it) if is_box_item(db, &it.item, items) => Some((
                it.type_arguments
                    .first()
                    .cloned()
                    .unwrap_or_else(Ty::unknown),
                Mutability::Immutable,
            )),
            TyKind::Reference(it) => Some((it.referenced.clone(), it.mutability)),
            TyKind::Pointer(it) if explicit => Some((it.referenced.clone(), it.mutability)),
            _ => None,
        }
    }

    /// The type of the last field of a struct, recursively, or `self` if it isn't a struct or
    /// tuple. Returns `None` on cycles and unknown field types.
    pub fn struct_tail(&self, db: &RoverDb) -> Option<Ty> {
        let mut ancestors = FxHashSet::default();
        ancestors.insert(self.clone());
        let mut ty = self.clone();
        loop {
            ty = match ty.kind() {
                TyKind::Adt(adt) => {
                    let AnyRsStructOrEnumItemElement::StructItem(item) = &adt.item else {
                        return Some(ty);
                    };
                    let type_ref = item.fields(db).last()?.type_reference(db)?;
                    let field_ty = type_ref
                        .raw_type(db)
                        .substitute(&adt.type_parameter_values(db));
                    if !ancestors.insert(field_ty.clone()) {
                        return None;
                    }
                    field_ty
                }
                TyKind::Tuple(tuple) => tuple.types.last()?.clone(),
                _ => return Some(ty),
            };
        }
    }

    /// Whether values of this type are moved rather than copied. `Self` is assumed to be
    /// copyable since its inference is not reliable enough.
    pub fn is_moves_by_default(&self, lookup: &ImplLookup<'_>) -> bool {
        match self.kind() {
            TyKind::Unknown | TyKind::Reference(_) | TyKind::Pointer(_) => false,
            TyKind::Tuple(it) => it.types.iter().any(|it| it.is_moves_by_default(lookup)),
            TyKind::Array(it) => it.base.is_moves_by_default(lookup),
            TyKind::Slice(it) => it.element_type.is_moves_by_default(lookup),
            TyKind::TypeParameter(it) => {
                it.parameter != TypeParameter::Self_ && lookup.is_copy(self).is_false()
            }
            _ => lookup.is_copy(self).is_false(),
        }
    }

    pub fn is_box(&self, db: &RoverDb) -> bool {
        matches!(self.kind(), TyKind::Adt(it) if is_box_item(db, &it.item, None))
    }
}

fn is_box_item(
    db: &RoverDb,
    item: &AnyRsStructOrEnumItemElement,
    items: Option<&KnownItems>,
) -> bool {
    let box_ = match items {
        Some(items) => items.box_(db),
        None => item.known_items(db).box_(db),
    };
    box_.as_ref() == Some(item)
}

fn all_equivalent(a: &[Ty], b: &[Ty]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.is_equivalent_to_inner(b))
}

impl PartialEq for Ty {
    fn eq(&self, other: &Ty) -> bool {
        self.ptr_eq(other) || (self.0.hash == other.0.hash && self.0.kind == other.0.kind)
    }
}

impl Eq for Ty {}

impl Hash for Ty {
    fn hash<H: Hasher>(&self, state: &mut H) {
        state.write_u64(self.0.hash);
    }
}

impl fmt::Debug for Ty {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.kind().fmt(f)
    }
}

impl Kind for Ty {
    fn flags(&self) -> TypeFlags {
        self.0.flags
    }
}

impl TypeVisitable for Ty {
    fn visit_with<V: TypeVisitor>(&self, visitor: &mut V) -> bool {
        visitor.visit_ty(self)
    }

    fn super_visit_with<V: TypeVisitor>(&self, visitor: &mut V) -> bool {
        match self.kind() {
            TyKind::Adt(it) => {
                it.type_arguments.iter().any(|it| it.visit_with(visitor))
                    || it.region_arguments.iter().any(|it| it.visit_with(visitor))
                    || it.const_arguments.iter().any(|it| it.visit_with(visitor))
            }
            TyKind::Tuple(it) => it.types.iter().any(|it| it.visit_with(visitor)),
            TyKind::Array(it) => it.base.visit_with(visitor) || it.const_.visit_with(visitor),
            TyKind::Slice(it) => it.element_type.visit_with(visitor),
            TyKind::Reference(it) => {
                it.referenced.visit_with(visitor) || it.region.visit_with(visitor)
            }
            TyKind::Pointer(it) => it.referenced.visit_with(visitor),
            TyKind::FunctionDef(it) => it.fn_sig.super_visit_with(visitor),
            TyKind::FunctionPointer(it) => it.fn_sig.super_visit_with(visitor),
            TyKind::Closure(it) => it.fn_sig.super_visit_with(visitor),
            TyKind::TraitObject(it) => {
                it.traits.iter().any(|it| it.visit_with(visitor)) || it.region.visit_with(visitor)
            }
            TyKind::Anon(it) => it.traits.iter().any(|it| it.visit_with(visitor)),
            TyKind::Projection(it) => {
                it.type_.visit_with(visitor)
                    || it.trait_.visit_with(visitor)
                    || it.target.visit_with(visitor)
            }
            TyKind::Unknown
            | TyKind::Never
            | TyKind::Unit(_)
            | TyKind::Bool(_)
            | TyKind::Char(_)
            | TyKind::Str(_)
            | TyKind::Integer(..)
            | TyKind::Float(..)
            | TyKind::TypeParameter(_)
            | TyKind::Infer(_)
            | TyKind::FreshInfer(_)
            | TyKind::Placeholder(_) => false,
        }
    }
}

impl TypeFoldable for Ty {
    fn fold_with<F: TypeFolder>(&self, folder: &mut F) -> Ty {
        folder.fold_ty(self.clone())
    }

    fn super_fold_with<F: TypeFolder>(&self, folder: &mut F) -> Ty {
        let kind = match self.kind() {
            TyKind::Unit(alias) if alias.is_some() => TyKind::Unit(alias.fold_with(folder)),
            TyKind::Bool(alias) if alias.is_some() => TyKind::Bool(alias.fold_with(folder)),
            TyKind::Char(alias) if alias.is_some() => TyKind::Char(alias.fold_with(folder)),
            TyKind::Str(alias) if alias.is_some() => TyKind::Str(alias.fold_with(folder)),
            TyKind::Integer(kind, alias) if alias.is_some() => {
                TyKind::Integer(*kind, alias.fold_with(folder))
            }
            TyKind::Float(kind, alias) if alias.is_some() => {
                TyKind::Float(*kind, alias.fold_with(folder))
            }
            TyKind::Adt(it) => TyKind::Adt(TyAdt {
                item: it.item.clone(),
                type_arguments: it.type_arguments.fold_with(folder),
                region_arguments: it.region_arguments.fold_with(folder),
                const_arguments: it.const_arguments.fold_with(folder),
                aliased_by: it.aliased_by.fold_with(folder),
            }),
            TyKind::Tuple(it) => TyKind::Tuple(TyTuple {
                types: it.types.fold_with(folder),
                aliased_by: it.aliased_by.fold_with(folder),
            }),
            TyKind::Array(it) => TyKind::Array(TyArray {
                base: it.base.fold_with(folder),
                const_: it.const_.fold_with(folder),
                aliased_by: it.aliased_by.fold_with(folder),
            }),
            TyKind::Slice(it) => TyKind::Slice(TySlice {
                element_type: it.element_type.fold_with(folder),
                aliased_by: it.aliased_by.fold_with(folder),
            }),
            TyKind::Reference(it) => TyKind::Reference(TyReference {
                referenced: it.referenced.fold_with(folder),
                mutability: it.mutability,
                region: it.region.fold_with(folder),
                aliased_by: it.aliased_by.fold_with(folder),
            }),
            TyKind::Pointer(it) => TyKind::Pointer(TyPointer {
                referenced: it.referenced.fold_with(folder),
                mutability: it.mutability,
                aliased_by: it.aliased_by.fold_with(folder),
            }),
            TyKind::FunctionDef(it) => TyKind::FunctionDef(TyFunctionDef {
                def: it.def.clone(),
                fn_sig: it.fn_sig.super_fold_with(folder),
                aliased_by: it.aliased_by.clone(),
            }),
            TyKind::FunctionPointer(it) => TyKind::FunctionPointer(TyFunctionPointer {
                fn_sig: it.fn_sig.super_fold_with(folder),
                aliased_by: it.aliased_by.clone(),
            }),
            TyKind::Closure(it) => TyKind::Closure(TyClosure {
                def: it.def.clone(),
                fn_sig: it.fn_sig.super_fold_with(folder),
                aliased_by: it.aliased_by.clone(),
            }),
            TyKind::TraitObject(it) => TyKind::TraitObject(TyTraitObject {
                traits: it.traits.fold_with(folder),
                region: it.region.fold_with(folder),
                has_unresolved_bound: it.has_unresolved_bound,
                aliased_by: it.aliased_by.fold_with(folder),
            }),
            TyKind::Anon(it) => TyKind::Anon(TyAnon {
                definition: it.definition.clone(),
                traits: it.traits.fold_with(folder),
            }),
            TyKind::Projection(it) => TyKind::Projection(TyProjection {
                type_: it.type_.fold_with(folder),
                trait_: it.trait_.fold_with(folder),
                target: it.target.fold_with(folder),
            }),
            TyKind::Unknown
            | TyKind::Never
            | TyKind::Unit(_)
            | TyKind::Bool(_)
            | TyKind::Char(_)
            | TyKind::Str(_)
            | TyKind::Integer(..)
            | TyKind::Float(..)
            | TyKind::TypeParameter(_)
            | TyKind::Infer(_)
            | TyKind::FreshInfer(_)
            | TyKind::Placeholder(_) => return self.clone(),
        };
        Ty::new(kind)
    }
}

/// The kinds of types; one variant per IntelliJ-Rust `Ty` class.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum TyKind {
    /// `TyUnknown`: a type that couldn't be inferred or resolved.
    Unknown,
    /// `TyNever`: the `!` type, e.g. of `panic!()`.
    Never,
    /// `TyUnit`: `()`.
    Unit(AliasedBy),
    Bool(AliasedBy),
    Char(AliasedBy),
    Str(AliasedBy),
    Integer(TyInteger, AliasedBy),
    Float(TyFloat, AliasedBy),
    Adt(TyAdt),
    Tuple(TyTuple),
    Array(TyArray),
    Slice(TySlice),
    Reference(TyReference),
    Pointer(TyPointer),
    FunctionDef(TyFunctionDef),
    FunctionPointer(TyFunctionPointer),
    Closure(TyClosure),
    TraitObject(TyTraitObject),
    Anon(TyAnon),
    TypeParameter(TyTypeParameter),
    Projection(TyProjection),
    Infer(TyInfer),
    FreshInfer(FreshTyInfer),
    Placeholder(TyPlaceholder),
}

impl TyKind {
    fn compute_flags(&self) -> TypeFlags {
        match self {
            TyKind::Unknown
            | TyKind::Never
            | TyKind::Unit(_)
            | TyKind::Bool(_)
            | TyKind::Char(_)
            | TyKind::Str(_)
            | TyKind::Integer(..)
            | TyKind::Float(..)
            | TyKind::FreshInfer(_) => TypeFlags::empty(),
            TyKind::Adt(it) => {
                merge_flags(&it.type_arguments)
                    | merge_flags(&it.region_arguments)
                    | merge_flags(&it.const_arguments)
            }
            TyKind::Tuple(it) => merge_flags(&it.types),
            TyKind::Array(it) => it.base.flags() | it.const_.flags(),
            TyKind::Slice(it) => it.element_type.flags(),
            TyKind::Reference(it) => it.referenced.flags() | it.region.flags(),
            TyKind::Pointer(it) => it.referenced.flags(),
            TyKind::FunctionDef(it) => it.fn_sig.flags(),
            TyKind::FunctionPointer(it) => it.fn_sig.flags(),
            TyKind::Closure(it) => it.fn_sig.flags(),
            TyKind::TraitObject(it) => merge_elements_flags(&it.traits) | it.region.flags(),
            TyKind::Anon(it) => merge_elements_flags(&it.traits) | TypeFlags::HAS_TY_OPAQUE,
            TyKind::TypeParameter(_) => TypeFlags::HAS_TY_TYPE_PARAMETER,
            TyKind::Projection(it) => {
                it.type_.flags()
                    | merge_element_flags(&it.trait_)
                    | merge_element_flags(&it.target)
                    | TypeFlags::HAS_TY_PROJECTION
            }
            TyKind::Infer(_) => TypeFlags::HAS_TY_INFER,
            TyKind::Placeholder(_) => TypeFlags::HAS_TY_PLACEHOLDER,
        }
    }
}

macro_rules! ty_from_kind {
    ($($payload:ident => $variant:ident,)+) => {
        $(
            impl From<$payload> for Ty {
                fn from(it: $payload) -> Ty {
                    Ty::new(TyKind::$variant(it))
                }
            }
        )+
    };
}

ty_from_kind! {
    TyAdt => Adt,
    TyTuple => Tuple,
    TyArray => Array,
    TySlice => Slice,
    TyReference => Reference,
    TyPointer => Pointer,
    TyFunctionDef => FunctionDef,
    TyFunctionPointer => FunctionPointer,
    TyClosure => Closure,
    TyTraitObject => TraitObject,
    TyAnon => Anon,
    TyTypeParameter => TypeParameter,
    TyProjection => Projection,
    TyInfer => Infer,
    FreshTyInfer => FreshInfer,
    TyPlaceholder => Placeholder,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Mutability {
    Mutable,
    Immutable,
}

impl Mutability {
    pub const DEFAULT_MUTABILITY: Mutability = Mutability::Mutable;

    pub fn is_mut(self) -> bool {
        self == Mutability::Mutable
    }

    pub fn value_of(mutable: bool) -> Mutability {
        if mutable {
            Mutability::Mutable
        } else {
            Mutability::Immutable
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AutoBorrowMutability {
    Mutable { allow_two_phase_borrow: bool },
    Immutable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BorrowKind {
    /// `&expr` or `&mut expr`
    Ref,
    /// `&raw const expr` or `&raw mut expr`
    Raw,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Unsafety {
    Unsafe,
    Normal,
}

impl Unsafety {
    pub fn from_boolean(unsafe_: bool) -> Unsafety {
        if unsafe_ {
            Unsafety::Unsafe
        } else {
            Unsafety::Normal
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum TyInteger {
    U8,
    U16,
    U32,
    U64,
    U128,
    USize,
    I8,
    I16,
    I32,
    I64,
    I128,
    ISize,
}

impl TyInteger {
    pub const DEFAULT: TyInteger = TyInteger::I32;

    pub const VALUES: [TyInteger; 12] = [
        TyInteger::U8,
        TyInteger::U16,
        TyInteger::U32,
        TyInteger::U64,
        TyInteger::U128,
        TyInteger::USize,
        TyInteger::I8,
        TyInteger::I16,
        TyInteger::I32,
        TyInteger::I64,
        TyInteger::I128,
        TyInteger::ISize,
    ];

    pub const NAMES: [&'static str; 12] = [
        "u8", "u16", "u32", "u64", "u128", "usize", "i8", "i16", "i32", "i64", "i128", "isize",
    ];

    pub fn name(self) -> &'static str {
        TyInteger::NAMES[self as usize]
    }

    pub fn ordinal(self) -> usize {
        self as usize
    }

    pub fn from_name(name: &str) -> Option<TyInteger> {
        TyInteger::VALUES.into_iter().find(|it| it.name() == name)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum TyFloat {
    F32,
    F64,
}

impl TyFloat {
    pub const DEFAULT: TyFloat = TyFloat::F64;

    pub const VALUES: [TyFloat; 2] = [TyFloat::F32, TyFloat::F64];

    pub const NAMES: [&'static str; 2] = ["f32", "f64"];

    pub fn name(self) -> &'static str {
        TyFloat::NAMES[self as usize]
    }

    pub fn ordinal(self) -> usize {
        self as usize
    }

    pub fn from_name(name: &str) -> Option<TyFloat> {
        TyFloat::VALUES.into_iter().find(|it| it.name() == name)
    }
}

/// An IntelliJ-Rust `RsStructOrEnumItemElement`: a struct, union or enum.
#[derive(Debug, Clone)]
pub enum AnyRsStructOrEnumItemElement {
    StructItem(PsiNode<RsStructItem>),
    EnumItem(PsiNode<RsEnumItem>),
}

impl AnyRsStructOrEnumItemElement {
    pub fn node_key(&self) -> NodeKey {
        match self {
            AnyRsStructOrEnumItemElement::StructItem(it) => it.node_key(),
            AnyRsStructOrEnumItemElement::EnumItem(it) => it.node_key(),
        }
    }
}

impl PsiElement for AnyRsStructOrEnumItemElement {
    fn psi(&self) -> PsiNode<RsNode> {
        match self {
            AnyRsStructOrEnumItemElement::StructItem(it) => it.upcast(),
            AnyRsStructOrEnumItemElement::EnumItem(it) => it.upcast(),
        }
    }

    fn node_key(&self) -> NodeKey {
        AnyRsStructOrEnumItemElement::node_key(self)
    }
}

impl RsElement for AnyRsStructOrEnumItemElement {}

impl FromPsiNode for AnyRsStructOrEnumItemElement {
    fn from_psi_node(node: PsiNode<RsNode>) -> Option<AnyRsStructOrEnumItemElement> {
        Some(match SyntaxKind::from_raw(node.raw_kind())? {
            SyntaxKind::STRUCT_ITEM => AnyRsStructOrEnumItemElement::StructItem(node.cast()?),
            SyntaxKind::ENUM_ITEM => AnyRsStructOrEnumItemElement::EnumItem(node.cast()?),
            _ => return None,
        })
    }
}

impl From<PsiNode<RsStructItem>> for AnyRsStructOrEnumItemElement {
    fn from(it: PsiNode<RsStructItem>) -> AnyRsStructOrEnumItemElement {
        AnyRsStructOrEnumItemElement::StructItem(it)
    }
}

impl From<PsiNode<RsEnumItem>> for AnyRsStructOrEnumItemElement {
    fn from(it: PsiNode<RsEnumItem>) -> AnyRsStructOrEnumItemElement {
        AnyRsStructOrEnumItemElement::EnumItem(it)
    }
}

impl PartialEq for AnyRsStructOrEnumItemElement {
    fn eq(&self, other: &AnyRsStructOrEnumItemElement) -> bool {
        self.node_key() == other.node_key()
    }
}

impl Eq for AnyRsStructOrEnumItemElement {}

impl Hash for AnyRsStructOrEnumItemElement {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.node_key().hash(state);
    }
}

/// A struct, enum or union type. "ADT" stands for "Algebraic Data Type".
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TyAdt {
    pub item: AnyRsStructOrEnumItemElement,
    pub type_arguments: Vec<Ty>,
    pub region_arguments: Vec<Region>,
    pub const_arguments: Vec<Const>,
    pub aliased_by: AliasedBy,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TyTuple {
    pub types: Vec<Ty>,
    pub aliased_by: AliasedBy,
}

impl TyTuple {
    pub fn new(types: Vec<Ty>) -> TyTuple {
        debug_assert!(!types.is_empty());
        TyTuple {
            types,
            aliased_by: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TyArray {
    pub base: Ty,
    pub const_: Const,
    pub aliased_by: AliasedBy,
}

impl TyArray {
    pub fn new(base: Ty, const_: Const) -> TyArray {
        TyArray {
            base,
            const_,
            aliased_by: None,
        }
    }

    pub fn size(&self) -> Option<i64> {
        self.const_.as_long()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TySlice {
    pub element_type: Ty,
    pub aliased_by: AliasedBy,
}

impl TySlice {
    pub fn new(element_type: Ty) -> TySlice {
        TySlice {
            element_type,
            aliased_by: None,
        }
    }
}

/// A reference type. Lifetimes are ignored by equality because we don't know how to compare
/// them yet.
#[derive(Debug, Clone)]
pub struct TyReference {
    pub referenced: Ty,
    pub mutability: Mutability,
    pub region: Region,
    pub aliased_by: AliasedBy,
}

impl TyReference {
    pub fn new(referenced: Ty, mutability: Mutability) -> TyReference {
        TyReference {
            referenced,
            mutability,
            region: Region::ReUnknown,
            aliased_by: None,
        }
    }
}

impl PartialEq for TyReference {
    fn eq(&self, other: &TyReference) -> bool {
        self.referenced == other.referenced
            && self.mutability == other.mutability
            && self.aliased_by == other.aliased_by
    }
}

impl Eq for TyReference {}

impl Hash for TyReference {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.referenced.hash(state);
        self.mutability.hash(state);
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TyPointer {
    pub referenced: Ty,
    pub mutability: Mutability,
    pub aliased_by: AliasedBy,
}

impl TyPointer {
    pub fn new(referenced: Ty, mutability: Mutability) -> TyPointer {
        TyPointer {
            referenced,
            mutability,
            aliased_by: None,
        }
    }
}

/// A function signature: the shared part of `TyFunctionBase` types.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FnSig {
    pub param_types: Vec<Ty>,
    pub ret_type: Ty,
    pub unsafety: Unsafety,
}

impl FnSig {
    pub fn new(param_types: Vec<Ty>, ret_type: Ty, unsafety: Unsafety) -> FnSig {
        FnSig {
            param_types,
            ret_type,
            unsafety,
        }
    }

    pub fn flags(&self) -> TypeFlags {
        merge_flags(&self.param_types) | self.ret_type.flags()
    }

    pub fn is_equivalent_to_inner(&self, other: &FnSig) -> bool {
        all_equivalent(&self.param_types, &other.param_types)
            && self.ret_type.is_equivalent_to_inner(&other.ret_type)
            && self.unsafety == other.unsafety
    }
}

impl TypeVisitable for FnSig {
    fn super_visit_with<V: TypeVisitor>(&self, visitor: &mut V) -> bool {
        self.param_types.iter().any(|it| it.visit_with(visitor))
            || self.ret_type.visit_with(visitor)
    }
}

impl TypeFoldable for FnSig {
    fn super_fold_with<F: TypeFolder>(&self, folder: &mut F) -> FnSig {
        FnSig {
            param_types: self.param_types.fold_with(folder),
            ret_type: self.ret_type.fold_with(folder),
            unsafety: self.unsafety,
        }
    }
}

/// An element that can be called using `RsCallExpr`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum RsCallable {
    Function(PsiNode<RsFunction>),
    EnumVariant(PsiNode<RsEnumVariant>),
    StructItem(PsiNode<RsStructItem>),
}

/// The type of a function item, e.g. of `foo` in `let a = foo;`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TyFunctionDef {
    pub def: RsCallable,
    pub fn_sig: FnSig,
    pub aliased_by: AliasedBy,
}

impl TyFunctionDef {
    pub fn new(def: RsCallable, fn_sig: FnSig) -> TyFunctionDef {
        TyFunctionDef {
            def,
            fn_sig,
            aliased_by: None,
        }
    }
}

/// A function pointer type, e.g. `fn(i32) -> i32`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TyFunctionPointer {
    pub fn_sig: FnSig,
    pub aliased_by: AliasedBy,
}

impl TyFunctionPointer {
    pub fn new(fn_sig: FnSig) -> TyFunctionPointer {
        TyFunctionPointer {
            fn_sig,
            aliased_by: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TyClosure {
    pub def: PsiNode<RsLambdaExpr>,
    pub fn_sig: FnSig,
    pub aliased_by: AliasedBy,
}

impl TyClosure {
    pub fn new(def: PsiNode<RsLambdaExpr>, fn_sig: FnSig) -> TyClosure {
        TyClosure {
            def,
            fn_sig,
            aliased_by: None,
        }
    }
}

/// A trait object type, e.g. `dyn Trait`. Not to be confused with a trait.
#[derive(Debug, Clone)]
pub struct TyTraitObject {
    pub traits: Vec<BoundElement<PsiNode<RsTraitItem>>>,
    pub region: Region,
    pub has_unresolved_bound: bool,
    pub aliased_by: AliasedBy,
}

impl TyTraitObject {
    pub fn new(
        traits: Vec<BoundElement<PsiNode<RsTraitItem>>>,
        region: Region,
        has_unresolved_bound: bool,
    ) -> TyTraitObject {
        debug_assert!(
            !traits.is_empty(),
            "Can't construct TyTraitObject from empty list of trait bounds"
        );
        TyTraitObject {
            traits,
            region,
            has_unresolved_bound,
            aliased_by: None,
        }
    }

    pub fn type_parameter_values(&self) -> Substitution {
        self.traits
            .iter()
            .fold(Substitution::empty(), |acc, it| &acc + &it.subst)
    }
}

impl PartialEq for TyTraitObject {
    fn eq(&self, other: &TyTraitObject) -> bool {
        self.traits == other.traits && self.aliased_by == other.aliased_by
    }
}

impl Eq for TyTraitObject {}

impl Hash for TyTraitObject {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.traits.hash(state);
    }
}

/// An `impl Trait` type.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TyAnon {
    pub definition: Option<PsiNode<RsTraitType>>,
    pub traits: Vec<BoundElement<PsiNode<RsTraitItem>>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum TypeParameter {
    Self_,
    Named(PsiNode<RsTypeParameter>),
}

/// A type parameter, e.g. `T` in `fn foo<T>(t: T)`, or `Self`.
///
/// Equality only looks at [`TyTypeParameter::parameter`]; `trait_or_impl` records the item a
/// `Self` parameter belongs to, which determines its trait bounds.
#[derive(Debug, Clone)]
pub struct TyTypeParameter {
    pub parameter: TypeParameter,
    pub trait_or_impl: Option<AnyRsItemElement>,
}

impl TyTypeParameter {
    pub fn self_() -> TyTypeParameter {
        TyTypeParameter {
            parameter: TypeParameter::Self_,
            trait_or_impl: None,
        }
    }

    pub fn self_with_item(item: AnyRsItemElement) -> TyTypeParameter {
        TyTypeParameter {
            parameter: TypeParameter::Self_,
            trait_or_impl: Some(item),
        }
    }

    /// The same parameters from original and copy files (in completion) are treated as equal.
    pub fn named(db: &RoverDb, parameter: &PsiNode<RsTypeParameter>) -> TyTypeParameter {
        TyTypeParameter {
            parameter: TypeParameter::Named(original_or_self(db, parameter)),
            trait_or_impl: None,
        }
    }
}

impl PartialEq for TyTypeParameter {
    fn eq(&self, other: &TyTypeParameter) -> bool {
        self.parameter == other.parameter
    }
}

impl Eq for TyTypeParameter {}

impl Hash for TyTypeParameter {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.parameter.hash(state);
    }
}

/// A projection of an associated type, e.g. `<T as Trait>::Item`:
///
/// ```text
/// <T as Trait>::Item
///  |    |       |
///  type trait   target
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TyProjection {
    pub type_: Ty,
    pub trait_: BoundElement<PsiNode<RsTraitItem>>,
    pub target: BoundElement<PsiNode<RsTypeAlias>>,
}

impl TyProjection {
    pub fn type_parameter_values(&self) -> &Substitution {
        &self.target.subst
    }
}

static NEXT_INFER_VAR_ID: AtomicU64 = AtomicU64::new(0);

/// A fresh identifier for an inference variable. Variables are compared by identity, which the
/// id provides.
pub fn next_infer_var_id() -> u64 {
    NEXT_INFER_VAR_ID.fetch_add(1, Ordering::Relaxed)
}

/// An inference variable. The values of the variables are stored in the unification tables of
/// the inference context, keyed by the variable.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[allow(clippy::enum_variant_names)]
pub enum TyInfer {
    TyVar(TyVar),
    IntVar(IntVar),
    FloatVar(FloatVar),
}

/// A type variable. `origin` is the type the variable stands for (usually a type parameter),
/// if any; it doesn't take part in equality.
#[derive(Debug, Clone)]
pub struct TyVar {
    pub id: u64,
    pub origin: Option<Ty>,
}

impl TyVar {
    pub fn new(origin: Option<Ty>) -> TyVar {
        TyVar {
            id: next_infer_var_id(),
            origin,
        }
    }
}

impl PartialEq for TyVar {
    fn eq(&self, other: &TyVar) -> bool {
        self.id == other.id
    }
}

impl Eq for TyVar {}

impl Hash for TyVar {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct IntVar {
    pub id: u64,
}

impl IntVar {
    pub fn new() -> IntVar {
        IntVar {
            id: next_infer_var_id(),
        }
    }
}

impl Default for IntVar {
    fn default() -> IntVar {
        IntVar::new()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FloatVar {
    pub id: u64,
}

impl FloatVar {
    pub fn new() -> FloatVar {
        FloatVar {
            id: next_infer_var_id(),
        }
    }
}

impl Default for FloatVar {
    fn default() -> FloatVar {
        FloatVar::new()
    }
}

impl TyInfer {
    pub fn ty_var(origin: Option<Ty>) -> Ty {
        Ty::from(TyInfer::TyVar(TyVar::new(origin)))
    }

    pub fn int_var() -> Ty {
        Ty::from(TyInfer::IntVar(IntVar::new()))
    }

    pub fn float_var() -> Ty {
        Ty::from(TyInfer::FloatVar(FloatVar::new()))
    }
}

/// Inference variables with canonical ids, used for caching only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[allow(clippy::enum_variant_names)]
pub enum FreshTyInfer {
    TyVar(u32),
    IntVar(u32),
    FloatVar(u32),
}

/// The type of a `_` path parameter (like `Vec<_>`); it has to be replaced with a
/// [`TyInfer::TyVar`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TyPlaceholder {
    pub origin: PsiNode<RsInferType>,
}

/// Walks a type and all types reachable from it in depth-first pre-order.
pub struct TypeIterator {
    stack: Vec<Ty>,
}

impl TypeIterator {
    pub fn new(root: Ty) -> TypeIterator {
        TypeIterator { stack: vec![root] }
    }

    fn push_sub_types(&mut self, parent: &Ty) {
        // Types are pushed in reverse order to maintain a pre-order traversal, i.e. the order
        // in which the types are written.
        match parent.kind() {
            TyKind::Adt(it) => self.stack.extend(it.type_arguments.iter().rev().cloned()),
            TyKind::TraitObject(it) => {
                let values = it.type_parameter_values();
                self.stack.extend(values.types().rev().cloned());
            }
            TyKind::Projection(it) => {
                self.stack
                    .extend(it.type_parameter_values().types().rev().cloned());
            }
            TyKind::Array(it) => self.stack.push(it.base.clone()),
            TyKind::Pointer(it) => self.stack.push(it.referenced.clone()),
            TyKind::Reference(it) => self.stack.push(it.referenced.clone()),
            TyKind::Slice(it) => self.stack.push(it.element_type.clone()),
            TyKind::Tuple(it) => self.stack.extend(it.types.iter().rev().cloned()),
            TyKind::FunctionDef(TyFunctionDef { fn_sig, .. })
            | TyKind::FunctionPointer(TyFunctionPointer { fn_sig, .. })
            | TyKind::Closure(TyClosure { fn_sig, .. }) => {
                self.stack.push(fn_sig.ret_type.clone());
                self.stack.extend(fn_sig.param_types.iter().rev().cloned());
            }
            _ => {}
        }
    }
}

impl Iterator for TypeIterator {
    type Item = Ty;

    fn next(&mut self) -> Option<Ty> {
        let ty = self.stack.pop()?;
        self.push_sub_types(&ty);
        Some(ty)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::hash_map::DefaultHasher;

    use rover_syntax::generated::nodes::{RsLifetimeParameter, RsTypeAlias, RsTypeParameter};

    use super::*;
    use crate::psi::element::test_utils::{add_file, db_with_stubs, first_ast, first_stub};
    use crate::types::consts::const_::{
        ConstExpr, ConstExprValue, CtInferVar, CtUnevaluated, CtValue,
    };
    use crate::types::regions::region::ReEarlyBound;

    fn hash_of(value: &impl Hash) -> u64 {
        let mut hasher = DefaultHasher::new();
        value.hash(&mut hasher);
        hasher.finish()
    }

    fn i32() -> Ty {
        Ty::integer(TyInteger::I32)
    }

    fn ref_(ty: Ty) -> Ty {
        Ty::from(TyReference::new(ty, Mutability::Immutable))
    }

    fn tuple(types: Vec<Ty>) -> Ty {
        Ty::from(TyTuple::new(types))
    }

    fn int_const(value: i64) -> Const {
        Const::from(CtValue {
            expr: ConstExprValue::Integer {
                value,
                expected_ty: Ty::integer(TyInteger::USize),
            },
        })
    }

    struct ReplaceInfer(Ty);

    impl TypeFolder for ReplaceInfer {
        fn fold_ty(&mut self, ty: Ty) -> Ty {
            match ty.kind() {
                TyKind::Infer(_) => self.0.clone(),
                _ if ty.flags().contains(TypeFlags::HAS_TY_INFER) => ty.super_fold_with(self),
                _ => ty,
            }
        }
    }

    #[test]
    fn ty_and_const_are_thread_safe() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<Ty>();
        assert_send_sync::<Const>();
        assert_send_sync::<Region>();
        assert_send_sync::<Substitution>();
    }

    #[test]
    fn clone_shares_the_allocation() {
        let ty = tuple((0..1000).map(|_| ref_(i32())).collect());
        let clone = ty.clone();
        assert!(clone.ptr_eq(&ty));
        assert!(std::ptr::eq(clone.data(), ty.data()));
        assert_eq!(clone, ty);
        assert!(Ty::unknown().ptr_eq(&Ty::unknown()));
        assert!(i32().ptr_eq(&Ty::integer(TyInteger::I32)));
    }

    #[test]
    fn structurally_equal_types_are_equal_and_hash_alike() {
        let a = tuple(vec![
            ref_(i32()),
            Ty::bool(),
            Ty::from(TySlice::new(Ty::str())),
        ]);
        let b = tuple(vec![
            ref_(i32()),
            Ty::bool(),
            Ty::from(TySlice::new(Ty::str())),
        ]);
        assert!(!a.ptr_eq(&b));
        assert_eq!(a, b);
        assert_eq!(hash_of(&a), hash_of(&b));

        let c = tuple(vec![
            ref_(Ty::integer(TyInteger::I64)),
            Ty::bool(),
            Ty::str(),
        ]);
        assert_ne!(a, c);
        assert_ne!(Ty::integer(TyInteger::U8), Ty::integer(TyInteger::I8));
        assert_ne!(Ty::unit(), Ty::never());
    }

    #[test]
    fn reference_equality_ignores_regions() {
        let static_ref = Ty::from(TyReference {
            region: Region::ReStatic,
            ..TyReference::new(i32(), Mutability::Immutable)
        });
        assert_eq!(static_ref, ref_(i32()));
        assert_eq!(hash_of(&static_ref), hash_of(&ref_(i32())));
        assert_ne!(
            static_ref,
            Ty::from(TyReference::new(i32(), Mutability::Mutable))
        );
    }

    #[test]
    fn inference_variables_are_compared_by_identity() {
        let a = TyInfer::ty_var(None);
        let b = TyInfer::ty_var(None);
        assert_ne!(a, b);
        assert_eq!(a, a.clone());
        let TyKind::Infer(TyInfer::TyVar(var)) = a.kind() else {
            panic!()
        };
        let same = Ty::from(TyInfer::TyVar(TyVar {
            id: var.id,
            origin: Some(Ty::bool()),
        }));
        assert_eq!(a, same);
        assert_eq!(hash_of(&a), hash_of(&same));
    }

    #[test]
    fn flags_propagate_from_components() {
        assert_eq!(Ty::unknown().flags(), TypeFlags::empty());
        assert_eq!(i32().flags(), TypeFlags::empty());

        let var = TyInfer::ty_var(None);
        assert_eq!(var.flags(), TypeFlags::HAS_TY_INFER);
        let ty = tuple(vec![i32(), ref_(Ty::from(TySlice::new(var)))]);
        assert_eq!(ty.flags(), TypeFlags::HAS_TY_INFER);
        assert!(ty.has_type_flags(TypeFlags::HAS_TY_INFER));
        assert!(!ty.has_type_flags(TypeFlags::HAS_TY_TYPE_PARAMETER));

        let param = Ty::from(TyTypeParameter::self_());
        let fn_ptr = Ty::from(TyFunctionPointer::new(FnSig::new(
            vec![param],
            TyInfer::int_var(),
            Unsafety::Normal,
        )));
        assert_eq!(
            fn_ptr.flags(),
            TypeFlags::HAS_TY_TYPE_PARAMETER | TypeFlags::HAS_TY_INFER
        );

        let array = Ty::from(TyArray::new(i32(), Const::from(CtInferVar::new(None))));
        assert_eq!(array.flags(), TypeFlags::HAS_CT_INFER);
        let unevaluated = Const::from(CtUnevaluated {
            expr: ConstExpr::Constant {
                const_: Const::from(CtInferVar::new(None)),
                expected_ty: Ty::integer(TyInteger::USize),
            },
        });
        assert_eq!(
            unevaluated.flags(),
            TypeFlags::HAS_CT_UNEVALUATED | TypeFlags::HAS_CT_INFER
        );
        assert_eq!(
            Ty::from(TyArray::new(Ty::bool(), unevaluated)).flags(),
            TypeFlags::HAS_CT_UNEVALUATED | TypeFlags::HAS_CT_INFER
        );
    }

    #[test]
    fn folding_replaces_nested_types() {
        let var = TyInfer::ty_var(None);
        let ty = tuple(vec![
            ref_(var.clone()),
            Ty::from(TyArray::new(var, int_const(3))),
        ]);
        let folded = ty.fold_with(&mut ReplaceInfer(Ty::bool()));
        assert_eq!(
            folded,
            tuple(vec![
                ref_(Ty::bool()),
                Ty::from(TyArray::new(Ty::bool(), int_const(3)))
            ])
        );
        assert_eq!(folded.flags(), TypeFlags::empty());

        let unchanged = i32();
        assert!(
            unchanged
                .fold_with(&mut ReplaceInfer(Ty::bool()))
                .ptr_eq(&unchanged)
        );
    }

    #[test]
    fn array_size_comes_from_the_const() {
        let TyKind::Array(array) = Ty::from(TyArray::new(i32(), int_const(4))).kind().clone()
        else {
            panic!()
        };
        assert_eq!(array.size(), Some(4));
        assert_eq!(TyArray::new(i32(), Const::unknown()).size(), None);
        let value = ConstExpr::Value(ConstExprValue::Bool(true));
        assert_eq!(value.to_const().as_bool(), Some(true));
        assert!(ConstExpr::Error.to_const().is_unknown());
    }

    #[test]
    fn walk_is_preorder() {
        let ty = tuple(vec![ref_(i32()), Ty::from(TySlice::new(Ty::bool()))]);
        let walked: Vec<Ty> = ty.walk().collect();
        assert_eq!(
            walked,
            vec![
                ty.clone(),
                ref_(i32()),
                i32(),
                Ty::from(TySlice::new(Ty::bool())),
                Ty::bool(),
            ]
        );
        assert_eq!(ref_(ref_(i32())).strip_references(), i32());
    }

    #[test]
    fn aliases_are_equivalent_but_not_equal() {
        let db = db_with_stubs();
        let file = add_file(&db, "/main.rs", "type A = i32;\n");
        let alias = BoundElement::new(first_stub::<RsTypeAlias>(&db, file));
        let aliased = i32().with_alias(alias.clone());
        assert_ne!(aliased, i32());
        assert!(aliased.is_equivalent_to(Some(&i32())));
        assert_eq!(aliased.aliased_by(), Some(&alias));
        assert!(
            Ty::from(TyArray::new(aliased.clone(), int_const(2)))
                .is_equivalent_to(Some(&Ty::from(TyArray::new(i32(), int_const(2)))))
        );
        assert!(!aliased.is_equivalent_to(Some(&Ty::integer(TyInteger::U32))));
        assert!(!aliased.is_equivalent_to(None));
        assert!(Ty::unknown().with_alias(alias).ptr_eq(&Ty::unknown()));
    }

    #[test]
    fn type_parameters_compare_by_parameter() {
        let db = db_with_stubs();
        let file = add_file(&db, "/main.rs", "struct S<'a, T>(&'a T);\n");
        let stub = TyTypeParameter::named(&db, &first_stub::<RsTypeParameter>(&db, file));
        let ast = TyTypeParameter::named(&db, &first_ast::<RsTypeParameter>(&db, file));
        assert_eq!(Ty::from(stub.clone()), Ty::from(ast));
        assert_ne!(Ty::from(stub.clone()), Ty::from(TyTypeParameter::self_()));
        assert!(Ty::from(TyTypeParameter::self_()).is_self());

        let region = Region::from(ReEarlyBound::new(
            &db,
            &first_ast::<RsLifetimeParameter>(&db, file),
        ));
        let ty = Ty::from(TyReference {
            region,
            ..TyReference::new(Ty::from(stub), Mutability::Immutable)
        });
        assert_eq!(
            ty.flags(),
            TypeFlags::HAS_TY_TYPE_PARAMETER | TypeFlags::HAS_RE_EARLY_BOUND
        );
    }
}
