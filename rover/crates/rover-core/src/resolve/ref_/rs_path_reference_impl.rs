//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve/ref/RsPathReferenceImpl.kt

use std::hash::Hash;
use std::sync::Arc;

use rover_base::text::TextRange;
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind::*;
use rover_syntax::generated::nodes::{
    RsAssocTypeBinding, RsLifetime, RsPath, RsTraitItem, RsTypeAlias, RsTypeReference,
};
use rover_syntax::green::RawSyntaxKind;
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::token_set::TokenSet;
use rover_syntax::token_type::{RS_TYPES, token_set_of};
use rustc_hash::FxHashMap;

use crate::psi::element::{AnyRsElement, AnyRsMod, PsiNode, StubRef};
use crate::resolve::ref_::rs_path_reference::RsPathReference;
use crate::resolve::ref_::rs_reference::RsReference;
use crate::resolve::ref_::rs_reference_base::RsReferenceBase;
use crate::resolve::scope_entry::ScopeEntry;
use crate::resolve::{ImplLookup, PathResolutionContext, RsPathResolveKind, RsPathResolveResult};
use crate::types::bound_element::BoundElement;
use crate::types::rs_psi_substitution::{RsPsiSubstitution, Value};
use crate::types::substitution::FxIndexMap;

/// The resolve results of all paths of a caching root, see
/// [`RsPathReferenceImpl::get_root_caching_element`].
type NeighborPaths = FxHashMap<PsiNode<RsPath>, Vec<RsPathResolveResult<AnyRsElement>>>;

/// A reference of an `RsPath` outside of macro calls and attributes.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsPathReferenceImpl {
    base: RsReferenceBase<RsPath>,
}

impl RsPathReferenceImpl {
    const ALLOWED_CACHING_ROOTS: TokenSet =
        RS_TYPES.union(token_set_of(&[PATH, TYPE_ARGUMENT_LIST]));
    const ALLOWED_PARENT_FOR_PATH: TokenSet =
        RS_TYPES.union(token_set_of(&[TYPE_ARGUMENT_LIST, TRAIT_REF]));
    const ALLOWED_PARENT_FOR_OTHERS: TokenSet = RS_TYPES.union(token_set_of(&[
        TYPE_ARGUMENT_LIST,
        PATH,
        VALUE_PARAMETER,
        VALUE_PARAMETER_LIST,
        RET_TYPE,
        TRAIT_REF,
        BOUND,
        POLYBOUND,
        ASSOC_TYPE_BINDING,
    ]));

    pub fn new(element: PsiNode<RsPath>) -> RsPathReferenceImpl {
        RsPathReferenceImpl {
            base: RsReferenceBase::new(element),
        }
    }

    pub fn element(&self) -> &PsiNode<RsPath> {
        &self.base.element
    }

    fn is_reference_to_assoc_item(&self, db: &RoverDb, target: &AnyRsElement) -> bool {
        self.raw_multi_resolve(db)
            .iter()
            .any(|it| it.element == *target)
    }

    fn is_reference_to_non_assoc_item(&self, db: &RoverDb, target: &AnyRsElement) -> bool {
        todo!()
    }

    /// Paths resolved through the type inference of the enclosing function, for paths of path
    /// expressions.
    fn raw_multi_resolve_using_inference_cache(
        &self,
        db: &RoverDb,
    ) -> Option<Vec<RsPathResolveResult<AnyRsElement>>> {
        todo!()
    }

    /// Resolves and caches all paths of the caching root of the path at once, so that resolving
    /// `Foo<Foo<Foo<Foo>>>` costs `O(1)` instead of `O(4)`.
    fn raw_cached_multi_resolve(&self, db: &RoverDb) -> Vec<RsPathResolveResult<AnyRsElement>> {
        todo!()
    }

    /// Rebinds the path to the module `target` reusing the re-exporting prefix of the old path,
    /// e.g. `bar1::bar3::baz::foo` rather than `bar1::bar2::bar3::baz::foo` if `bar1`
    /// re-exports everything from `bar2`.
    fn bind_to_mod(&self, db: &RoverDb, editor: &mut SyntaxEditor, target: &AnyRsMod) -> bool {
        todo!()
    }

    /// The resolver of the caching root `root`: resolves all of its nested paths.
    fn resolve_root(db: &RoverDb, root: &AnyRsElement) -> Arc<NeighborPaths> {
        todo!()
    }

    /// The "caching root" of `path`: usually the topmost [`RsPath`] or [`RsTypeReference`]
    /// containing it, e.g. in `Foo<Bar<Baz>>` `Foo` is the caching root of `Bar` and `Baz`.
    pub fn get_root_caching_element(db: &RoverDb, path: &PsiNode<RsPath>) -> Option<AnyRsElement> {
        todo!()
    }

    fn get_root_caching_element_psi(db: &RoverDb, path: &PsiNode<RsPath>) -> Option<AnyRsElement> {
        todo!()
    }

    fn get_root_caching_element_stub(path: &StubRef) -> Option<StubRef> {
        todo!()
    }

    fn is_step_to_parent_allowed(child: Option<RawSyntaxKind>, parent: RawSyntaxKind) -> bool {
        let set = if child == Some(PATH.raw()) {
            RsPathReferenceImpl::ALLOWED_PARENT_FOR_PATH
        } else {
            RsPathReferenceImpl::ALLOWED_PARENT_FOR_OTHERS
        };
        set.contains(parent)
    }

    /// All nested paths whose caching root is `root`.
    pub fn collect_nested_paths_from_root(
        db: &RoverDb,
        root: &AnyRsElement,
    ) -> Vec<PsiNode<RsPath>> {
        todo!()
    }

    fn collect_nested_paths_from_root_psi(
        db: &RoverDb,
        root: &AnyRsElement,
    ) -> Vec<PsiNode<RsPath>> {
        todo!()
    }

    fn collect_nested_paths_from_root_stub(root: &StubRef) -> Vec<PsiNode<RsPath>> {
        todo!()
    }

    fn resolve_neighbor_paths_internal(
        db: &RoverDb,
        path: &PsiNode<RsPath>,
    ) -> Option<Arc<NeighborPaths>> {
        todo!()
    }

    /// The resolve results of `path` and all other paths with the same caching root.
    pub fn resolve_neighbor_paths(
        db: &RoverDb,
        path: &PsiNode<RsPath>,
    ) -> FxHashMap<PsiNode<RsPath>, Vec<RsPathResolveResult<AnyRsElement>>> {
        RsPathReferenceImpl::resolve_neighbor_paths_internal(db, path)
            .map(|paths| (*paths).clone())
            .unwrap_or_default()
    }
}

impl RsReference for RsPathReferenceImpl {
    fn element(&self) -> AnyRsElement {
        self.base.element.clone().into()
    }

    fn resolve(&self, db: &RoverDb) -> Option<AnyRsElement> {
        let mut resolved = self.raw_multi_resolve(db);
        if resolved.len() == 1 {
            resolved.pop().map(|it| it.element)
        } else {
            None
        }
    }

    fn multi_resolve(&self, db: &RoverDb) -> Vec<AnyRsElement> {
        self.raw_multi_resolve(db)
            .into_iter()
            .map(|it| it.element)
            .collect()
    }

    fn range_in_element(&self, db: &RoverDb) -> TextRange {
        self.base.range_in_element(db)
    }

    /// Avoids resolving paths of path expressions (which invokes the type inference of the
    /// enclosing function) whenever the kind of `target` allows it.
    fn is_reference_to(&self, db: &RoverDb, target: &AnyRsElement) -> bool {
        todo!()
    }

    fn handle_element_rename(&self, db: &RoverDb, editor: &mut SyntaxEditor, new_name: &str) {
        self.base.handle_element_rename(db, editor, new_name)
    }

    fn bind_to_element(
        &self,
        db: &RoverDb,
        editor: &mut SyntaxEditor,
        target: &AnyRsElement,
    ) -> bool {
        todo!()
    }
}

impl RsPathReference for RsPathReferenceImpl {
    fn path(&self) -> PsiNode<RsPath> {
        self.base.element.clone()
    }

    fn multi_resolve_if_visible(&self, db: &RoverDb) -> Vec<AnyRsElement> {
        self.raw_multi_resolve(db)
            .into_iter()
            .filter(|it| it.is_visible)
            .map(|it| it.element)
            .collect()
    }

    fn raw_multi_resolve(&self, db: &RoverDb) -> Vec<RsPathResolveResult<AnyRsElement>> {
        self.raw_multi_resolve_using_inference_cache(db)
            .unwrap_or_else(|| self.raw_cached_multi_resolve(db))
    }

    fn advanced_resolve(&self, db: &RoverDb) -> Option<BoundElement<AnyRsElement>> {
        todo!()
    }
}

fn is_associated_item_or_enum_variant_path(db: &RoverDb, path: &PsiNode<RsPath>) -> bool {
    todo!()
}

pub fn resolve_path_raw(
    db: &RoverDb,
    path: &PsiNode<RsPath>,
    lookup: Option<&ImplLookup>,
    resolve_assoc_items: bool,
) -> Vec<Box<dyn ScopeEntry>> {
    todo!()
}

fn resolve_path(
    db: &RoverDb,
    ctx: &PathResolutionContext,
    path: &PsiNode<RsPath>,
    kind: &RsPathResolveKind,
) -> Vec<RsPathResolveResult<AnyRsElement>> {
    todo!()
}

/// In `type A = Foo<T>`, `T` can be either a type or a const argument; types are preferred.
fn filter_resolve_results(
    db: &RoverDb,
    path: &PsiNode<RsPath>,
    result: Vec<RsPathResolveResult<AnyRsElement>>,
) -> Vec<RsPathResolveResult<AnyRsElement>> {
    todo!()
}

/// The generic arguments of `path` for the generic declaration `resolved` (or for
/// `given_generic_parameters` of it).
pub fn path_psi_subst(
    db: &RoverDb,
    path: &PsiNode<RsPath>,
    resolved: &AnyRsElement,
    given_generic_parameters: Option<&[AnyRsElement]>,
) -> RsPsiSubstitution {
    todo!()
}

fn associate_subst<Param, P, D>(
    parameters: &[Param],
    arguments: Option<&[P]>,
    are_optional_args: bool,
    default: impl Fn(&Param) -> Option<D>,
) -> FxIndexMap<Param, Value<P, D>>
where
    Param: Clone + Eq + Hash,
    P: Clone,
{
    todo!()
}

enum RsPsiPathParameters {
    /// `Foo<'a, Bar, Baz, 2+2, Item=i32>`
    InAngles {
        lifetime_args: Vec<PsiNode<RsLifetime>>,
        /// `RsTypeReference`s or `RsExpr`s.
        type_or_const_args: Vec<AnyRsElement>,
        assoc: Vec<PsiNode<RsAssocTypeBinding>>,
    },
    /// `Fn(i32, i32) -> i32`
    FnSugar {
        input_args: Vec<Option<PsiNode<RsTypeReference>>>,
        output_arg: Option<PsiNode<RsTypeReference>>,
    },
}

fn path_type_parameters(db: &RoverDb, path: &PsiNode<RsPath>) -> Option<RsPsiPathParameters> {
    todo!()
}

pub fn resolve_assoc_type_binding(
    db: &RoverDb,
    trait_: &PsiNode<RsTraitItem>,
    binding: &PsiNode<RsAssocTypeBinding>,
) -> Option<PsiNode<RsTypeAlias>> {
    todo!()
}

pub trait RsPathReferenceImplExt {
    /// Resolves the reference through type aliases.
    fn deep_resolve(&self, db: &RoverDb) -> Option<AnyRsElement>;

    /// Resolves the reference through type aliases.
    fn advanced_deep_resolve(&self, db: &RoverDb) -> Option<BoundElement<AnyRsElement>>;

    /// Like [`RsPathReference::advanced_resolve`], but resolves `Self::Type` and
    /// `<Foo as Trait>::Type` paths to the associated type of the concrete impl rather than of
    /// the trait.
    fn advanced_resolve_type_alias_to_impl(
        &self,
        db: &RoverDb,
    ) -> Option<BoundElement<AnyRsElement>>;

    fn try_resolve_type_alias_to_impl(&self, db: &RoverDb) -> Option<AnyRsElement>;

    fn resolve_type_alias_to_impl(&self, db: &RoverDb) -> Option<AnyRsElement>;
}

impl<R: RsPathReference + ?Sized> RsPathReferenceImplExt for R {
    fn deep_resolve(&self, db: &RoverDb) -> Option<AnyRsElement> {
        self.advanced_deep_resolve(db).map(|it| it.element)
    }

    fn advanced_deep_resolve(&self, db: &RoverDb) -> Option<BoundElement<AnyRsElement>> {
        todo!()
    }

    fn advanced_resolve_type_alias_to_impl(
        &self,
        db: &RoverDb,
    ) -> Option<BoundElement<AnyRsElement>> {
        try_advanced_resolve_type_alias_to_impl(db, self).or_else(|| self.advanced_resolve(db))
    }

    fn try_resolve_type_alias_to_impl(&self, db: &RoverDb) -> Option<AnyRsElement> {
        try_advanced_resolve_type_alias_to_impl(db, self).map(|it| it.element)
    }

    fn resolve_type_alias_to_impl(&self, db: &RoverDb) -> Option<AnyRsElement> {
        self.try_resolve_type_alias_to_impl(db)
            .or_else(|| self.resolve(db))
    }
}

fn resolve_through_type_aliases(
    db: &RoverDb,
    bound_element: BoundElement<AnyRsElement>,
) -> Option<BoundElement<AnyRsElement>> {
    todo!()
}

/// `path.reference.resolve()` resolves `<S as Trait>::Type` to the associated type of the
/// trait, which is handy for type inference, but not for users (who most likely want to go to
/// the declaration in the impl) and some other clients of name resolution. This selects the
/// concrete impl for a `Self`-qualified or explicitly type-qualified path resolved to an
/// associated type of a trait, and returns the associated type of that impl.
fn try_advanced_resolve_type_alias_to_impl(
    db: &RoverDb,
    reference: &(impl RsPathReference + ?Sized),
) -> Option<BoundElement<AnyRsElement>> {
    todo!()
}
