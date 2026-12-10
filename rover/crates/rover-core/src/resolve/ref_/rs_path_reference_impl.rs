//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve/ref/RsPathReferenceImpl.kt

use std::convert::Infallible;
use std::hash::Hash;
use std::sync::Arc;

use rover_base::text::TextRange;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind::*;
use rover_syntax::generated::nodes::{
    RsAssocTypeBinding, RsBound, RsExpr, RsImplItem, RsLifetime, RsLifetimeParameter, RsPath,
    RsPathExpr, RsPathType, RsPolybound, RsTraitItem, RsTraitRef, RsTypeAlias, RsTypeParamBounds,
    RsTypeParameter, RsTypeReference, RsWherePred,
};
use rover_syntax::green::RawSyntaxKind;
use rover_syntax::parser::rust_parser_util::PathParsingMode;
use rover_syntax::red::SyntaxNode;
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::token_set::TokenSet;
use rover_syntax::token_type::{RS_TYPES, token_set_of};
use rustc_hash::{FxHashMap, FxHashSet};

use crate::doc::psi::RsDocPathLinkParent;
use crate::psi::element::{
    AnyRsElement, AnyRsMod, AnyRsNamedElement, FromPsiNode, PsiElement, PsiNode, RsElement, RsNode,
    StubRef,
};
use crate::psi::ext::{
    AnyRsAbstractable, AnyRsGenericDeclaration, AnyRsGenericParameter, AnyRsTraitOrImpl,
    RsAbstractableExt, RsAbstractableOwner, RsElementPsiElementExt, RsGenericDeclarationExt,
    RsModExt, RsNamedElement, RsPathExt, RsQualifiedNamedElementExt, RsReferenceElement,
    RsReferenceElementBase, RsTraitItemExt, RsTraitOrImplExt, RsTypeDeclarationElement,
    RsTypeReferenceExt,
};
use crate::psi::rs_psi_factory::RsPsiFactory;
use crate::resolve::known_items::KnownItemsRsElementExt;
use crate::resolve::name_resolution::{
    NameResolutionTestmarks, process_assoc_type_variants_rs_trait_item,
    process_path_resolve_variants, process_path_resolve_variants_path_resolution_context,
};
use crate::resolve::namespace::NamespaceRsNamedElementExt;
use crate::resolve::processors::{
    AnyScopeEntry, collect_multiple_path_resolve_variants, collect_path_resolve_variants,
    collect_resolve_variants, collect_resolve_variants_as_scope_entries,
};
use crate::resolve::ref_::rs_path_reference::RsPathReference;
use crate::resolve::ref_::rs_reference::RsReference;
use crate::resolve::ref_::rs_reference_base::RsReferenceBase;
use crate::resolve::ref_::rs_resolve_cache::{ResolveCacheDependency, RsResolveCache};
use crate::resolve::scope_entry::{Namespace, Namespaces, ScopeEntry};
use crate::resolve::{ImplLookup, PathResolutionContext, RsPathResolveKind, RsPathResolveResult};
use crate::types::bound_element::BoundElement;
use crate::types::extensions::{ExtensionsPsiElementExt, ExtensionsRsTypeReferenceExt};
use crate::types::infer::fold::FoldExt;
use crate::types::infer::ty_lowering::TyLowering;
use crate::types::infer::type_inference::{ResolvedPathKind, RsInferenceData};
use crate::types::rs_psi_substitution::{
    AssocValue, RsPsiSubstitution, TypeDefault, TypeValue, Value,
};
use crate::types::substitution::FxIndexMap;
use crate::types::ty::{Ty, TyKind, TyProjection};
use crate::utils::evaluation::PathExprResolver;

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
        let path = self.element();
        let can_be_reference_to = if target.kind() == ENUM_VARIANT {
            // `<Foo as Bar>::Value` can't refer to an enum variant
            path.type_qual(db)
                .and_then(|type_qual| type_qual.trait_ref(db))
                .is_none()
        } else {
            !is_associated_item_or_enum_variant_path(db, path)
        };
        can_be_reference_to
            && resolve_path_raw(db, path, None, false)
                .iter()
                .any(|it| it.element() == *target)
    }

    /// Paths resolved through the type inference of the enclosing function, for paths of path
    /// expressions.
    fn raw_multi_resolve_using_inference_cache(
        &self,
        db: &RoverDb,
    ) -> Option<Vec<RsPathResolveResult<AnyRsElement>>> {
        let path_expr = self.element().parent(db)?.cast::<RsPathExpr>()?;
        let inference = path_expr.inference(db)?;
        let resolved = inference
            .get_resolved_path(&path_expr)
            .into_iter()
            .map(|result| {
                let is_visible = match &result.kind {
                    ResolvedPathKind::Item { is_visible, .. } => *is_visible,
                    ResolvedPathKind::AssocItem { .. } => true,
                };
                RsPathResolveResult::new(
                    result.element(),
                    result.subst,
                    is_visible,
                    Namespaces::empty(),
                )
            })
            .collect();
        Some(resolved)
    }

    /// Resolves and caches all paths of the caching root of the path at once, so that resolving
    /// `Foo<Foo<Foo<Foo>>>` costs `O(1)` instead of `O(4)`.
    fn raw_cached_multi_resolve(&self, db: &RoverDb) -> Vec<RsPathResolveResult<AnyRsElement>> {
        RsPathReferenceImpl::resolve_neighbor_paths_internal(db, self.element())
            .and_then(|paths| paths.get(self.element()).cloned())
            .unwrap_or_default()
    }

    /// Rebinds the path to the module `target` reusing the re-exporting prefix of the old path,
    /// e.g. `bar1::bar3::baz::foo` rather than `bar1::bar2::bar3::baz::foo` if `bar1`
    /// re-exports everything from `bar2`.
    fn bind_to_mod(&self, db: &RoverDb, editor: &mut SyntaxEditor, target: &AnyRsMod) -> bool {
        let element = self.element();
        if !element.is_at_least_edition_2018(db) {
            return false;
        }
        let Some(containing_mod) = element.containing_mod(db) else {
            return false;
        };
        let Some(mut target_path) = target.qualified_name_relative_to(db, &containing_mod) else {
            return false;
        };

        // Consider the old target (`element.reference.resolve()`) was
        // `bar1::bar2::bar3::bar4::foo`, the old path (`element`) was `bar1::bar3::bar4::foo`
        // (`bar1` re-exports everything from `bar2`) and the new target is
        // `bar1::bar2::bar3::baz::foo`. Then we want to reuse the `bar1::bar3` part of the old
        // path, so that the new path is `bar1::bar3::baz::foo`.
        let mut path_prefix = Some(element.clone());
        while let Some(prefix) = path_prefix {
            let module = prefix
                .reference(db)
                .and_then(|reference| reference.resolve(db))
                .and_then(|resolved| resolved.cast::<AnyRsMod>());
            if let Some(module) = module
                && target.super_mods(db).contains(&module)
            {
                let mod_full_path = module.qualified_name_relative_to(db, &containing_mod);
                let mod_short_path = prefix.text(db);
                if let Some(mod_full_path) = mod_full_path
                    && target_path.starts_with(&mod_full_path)
                {
                    target_path = target_path.replacen(&mod_full_path, &mod_short_path, 1);
                }
                break;
            }
            path_prefix = prefix.path(db);
        }

        let Some(new_path) =
            RsPsiFactory::new().try_create_path(&target_path, PathParsingMode::Type)
        else {
            return false;
        };
        let Some(old_path) = element.try_syntax(db) else {
            return false;
        };
        editor.replace(old_path, new_path.syntax().clone());
        true
    }

    /// The resolver of the caching root `root`: resolves all of its nested paths.
    fn resolve_root(db: &RoverDb, root: &AnyRsElement) -> Arc<NeighborPaths> {
        // Paths of path expressions go through the type inference cache
        debug_assert!(
            root.parent(db)
                .is_none_or(|parent| parent.kind() != PATH_EXPR)
        );
        let all_paths = RsPathReferenceImpl::collect_nested_paths_from_root(db, root);
        if all_paths.is_empty() {
            return Arc::default();
        }
        let ctx = PathResolutionContext::new(db, root.clone(), false, true, None);
        let mut resolved = NeighborPaths::default();
        if let [single_path] = all_paths.as_slice() {
            let kind = ctx.classify_path(single_path);
            resolved.insert(
                single_path.clone(),
                resolve_path(db, &ctx, single_path, &kind),
            );
        } else {
            let mut unqualified: FxIndexMap<RsPathResolveKind, Vec<PsiNode<RsPath>>> =
                FxIndexMap::default();
            let mut others = Vec::new();
            for path in all_paths {
                let kind = ctx.classify_path(&path);
                if matches!(kind, RsPathResolveKind::UnqualifiedPath { .. }) {
                    unqualified.entry(kind).or_default().push(path);
                } else {
                    others.push((path, kind));
                }
            }
            for (kind, paths) in &unqualified {
                let variants =
                    collect_multiple_path_resolve_variants(db, &ctx, paths, |processor| {
                        process_path_resolve_variants_path_resolution_context(
                            db, &ctx, kind, processor,
                        )
                    });
                for (path, result) in variants {
                    let result = filter_resolve_results(db, &path, result);
                    resolved.insert(path, result);
                }
            }
            for (path, kind) in others {
                let result = resolve_path(db, &ctx, &path, &kind);
                resolved.insert(path, result);
            }
        }
        debug_assert!(
            resolved
                .values()
                .flatten()
                .all(|it| !it.resolved_subst.has_ty_infer())
        );
        Arc::new(resolved)
    }

    /// The "caching root" of `path`: usually the topmost [`RsPath`] or [`RsTypeReference`]
    /// containing it, e.g. in `Foo<Bar<Baz>>` `Foo` is the caching root of `Bar` and `Baz`.
    pub fn get_root_caching_element(db: &RoverDb, path: &PsiNode<RsPath>) -> Option<AnyRsElement> {
        // Traversing stubs is much faster than traversing the syntax tree
        if path.is_stub_based()
            && let Some(stub) = path.stub(db)
        {
            return RsPathReferenceImpl::get_root_caching_element_stub(&stub)
                .and_then(|root| root.psi::<RsNode>())
                .and_then(AnyRsElement::from_psi_node);
        }
        RsPathReferenceImpl::get_root_caching_element_psi(db, path)
    }

    fn get_root_caching_element_psi(db: &RoverDb, path: &PsiNode<RsPath>) -> Option<AnyRsElement> {
        let mut root: Option<SyntaxNode> = None;
        let mut element = path.try_syntax(db)?;
        let mut element_type = PATH.raw();
        let mut prev_element_type = None;
        loop {
            if !RsPathReferenceImpl::is_step_to_parent_allowed(prev_element_type, element_type) {
                break;
            }
            let Some(parent) = element.parent() else {
                break;
            };
            let parent_type = parent.kind();
            if parent_type == PATH_EXPR.raw() {
                break;
            }
            if RsPathReferenceImpl::ALLOWED_CACHING_ROOTS.contains(element_type) {
                root = Some(element.clone());
            }
            prev_element_type = Some(element_type);
            element = parent;
            element_type = parent_type;
        }
        root.and_then(|root| AnyRsElement::from_psi_node(PsiNode::new(RsNode::from(root))))
    }

    fn get_root_caching_element_stub(path: &StubRef) -> Option<StubRef> {
        let mut root = None;
        let mut element = path.clone();
        let mut element_type = PATH.raw();
        let mut prev_element_type = None;
        loop {
            if !RsPathReferenceImpl::is_step_to_parent_allowed(prev_element_type, element_type) {
                break;
            }
            let Some(parent) = element.parent() else {
                break;
            };
            let parent_type = parent.raw_kind();
            if parent_type == PATH_EXPR.raw() {
                break;
            }
            if RsPathReferenceImpl::ALLOWED_CACHING_ROOTS.contains(element_type) {
                root = Some(element.clone());
            }
            prev_element_type = Some(element_type);
            element = parent;
            element_type = parent_type;
        }
        root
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
        if root.is_stub_based()
            && let Some(stub) = root.psi().stub(db)
        {
            return RsPathReferenceImpl::collect_nested_paths_from_root_stub(&stub);
        }
        RsPathReferenceImpl::collect_nested_paths_from_root_psi(db, root)
    }

    fn collect_nested_paths_from_root_psi(
        db: &RoverDb,
        root: &AnyRsElement,
    ) -> Vec<PsiNode<RsPath>> {
        debug_assert!(RsPathReferenceImpl::ALLOWED_CACHING_ROOTS.contains(root.raw_kind()));
        let Some(root_node) = root.psi().try_syntax(db) else {
            return Vec::new();
        };

        let mut result = Vec::new();
        let mut queue = vec![root_node];
        while let Some(next_element) = queue.pop() {
            if let Some(path) = RsPath::cast(next_element.clone()) {
                let path = PsiNode::new(path);
                debug_assert!(
                    RsPathReferenceImpl::get_root_caching_element_psi(db, &path).as_ref()
                        == Some(root)
                );
                result.push(path);
            }
            let next_element_type = next_element.kind();
            queue.extend(next_element.children().filter(|child| {
                RsPathReferenceImpl::is_step_to_parent_allowed(
                    Some(child.kind()),
                    next_element_type,
                )
            }));
        }
        result
    }

    fn collect_nested_paths_from_root_stub(root: &StubRef) -> Vec<PsiNode<RsPath>> {
        debug_assert!(RsPathReferenceImpl::ALLOWED_CACHING_ROOTS.contains(root.raw_kind()));

        let mut result = Vec::new();
        let mut queue = vec![root.clone()];
        while let Some(next_stub) = queue.pop() {
            if let Some(path) = next_stub.psi::<RsPath>() {
                debug_assert!(
                    RsPathReferenceImpl::get_root_caching_element_stub(&next_stub)
                        .is_some_and(|it| it.node_key() == root.node_key())
                );
                result.push(path);
            }
            let next_stub_type = next_stub.raw_kind();
            queue.extend(next_stub.children().filter(|child| {
                RsPathReferenceImpl::is_step_to_parent_allowed(
                    Some(child.raw_kind()),
                    next_stub_type,
                )
            }));
        }
        result
    }

    fn resolve_neighbor_paths_internal(
        db: &RoverDb,
        path: &PsiNode<RsPath>,
    ) -> Option<Arc<NeighborPaths>> {
        let root = RsPathReferenceImpl::get_root_caching_element(db, path)?;
        RsResolveCache::get_instance(db).resolve_with_caching(
            db,
            &root,
            ResolveCacheDependency::LocalAndRustStructure,
            |root| RsPathReferenceImpl::resolve_root(db, root),
        )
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
        if matches!(target.kind(), NAMED_FIELD_DECL | TUPLE_FIELD_DECL) {
            return false;
        }

        let path = self.element();
        let path_parent = path.parent(db);
        let parent_kind = path_parent.as_ref().map(PsiNode::kind);

        if AnyRsMod::can_cast(target.raw_kind()) {
            let can_refer_to_mod = path_parent.as_ref().is_some_and(|parent| {
                matches!(
                    parent.kind(),
                    PATH | USE_SPECK
                        | VIS_RESTRICTION
                        | VALUE_PATH_CODE_FRAGMENT_ELEMENT
                        | TYPE_PATH_CODE_FRAGMENT_ELEMENT
                ) || RsDocPathLinkParent::can_cast(parent.raw_kind())
            });
            return can_refer_to_mod && self.is_reference_to_non_assoc_item(db, target);
        }

        if let Some(named) = target.cast::<AnyRsNamedElement>()
            && !path
                .allowed_namespaces(db, false, path_parent.as_ref())
                .intersects(named.namespaces(db))
        {
            return false;
        }

        let assoc_item = target
            .cast::<AnyRsAbstractable>()
            .map(|abstractable| {
                let owner = abstractable.owner(db);
                (abstractable, owner)
            })
            .filter(|(_, owner)| owner.is_impl_or_trait());
        let Some((abstractable, owner)) = assoc_item else {
            return self.is_reference_to_non_assoc_item(db, target);
        };
        let is_type_alias = target.kind() == TYPE_ALIAS;
        let is_unqualified = || path.path(db).is_none() && path.type_qual(db).is_none();

        // If the path is an expression, `path.reference.resolve()` invokes type inference for
        // the function containing the path, which can be very heavy. Trying to avoid it.
        if parent_kind == Some(PATH_EXPR) {
            if is_type_alias || is_unqualified() {
                return false;
            }
            let resolved_raw = resolve_path_raw(db, path, None, true);
            let resolves_to = |element: &AnyRsElement| {
                resolved_raw
                    .iter()
                    .any(|it| it.element().node_key() == element.node_key())
            };
            match owner {
                RsAbstractableOwner::Free
                | RsAbstractableOwner::Foreign
                | RsAbstractableOwner::Impl {
                    is_inherent: true, ..
                } => resolves_to(target),
                RsAbstractableOwner::Impl {
                    is_inherent: false, ..
                } => {
                    if let [single] = resolved_raw.as_slice()
                        && single.element() == *target
                    {
                        return true;
                    }
                    let Some(super_item) = abstractable.super_item(db) else {
                        return false;
                    };
                    let can_be_reference_to = resolved_raw.iter().any(|it| {
                        let element = it.element().node_key();
                        element == target.node_key() || element == super_item.node_key()
                    });
                    can_be_reference_to && self.is_reference_to_assoc_item(db, target)
                }
                RsAbstractableOwner::Trait(_) => {
                    resolves_to(target) && self.is_reference_to_assoc_item(db, target)
                }
            }
        } else {
            if is_type_alias && parent_kind == Some(ASSOC_TYPE_BINDING) {
                return self.is_reference_to_assoc_item(db, target);
            }
            if parent_kind == Some(USE_SPECK) || is_unqualified() {
                return false;
            }
            self.is_reference_to_assoc_item(db, target)
        }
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
        target
            .cast::<AnyRsMod>()
            .is_some_and(|module| self.bind_to_mod(db, editor, &module))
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
        if let Some(mut result) = self.raw_multi_resolve_using_inference_cache(db) {
            if result.len() != 1 {
                return None;
            }
            let single = result.pop()?;
            return Some(BoundElement::with_subst(
                single.element,
                single.resolved_subst,
            ));
        }

        let element = self.element();
        let resolved_nested_paths = RsPathReferenceImpl::resolve_neighbor_paths(db, element);
        let resolved = match resolved_nested_paths.get(element).map(Vec::as_slice) {
            Some([single]) => single.clone(),
            _ => return None,
        };
        Some(TyLowering::lower_path_generics(
            db,
            element,
            resolved.element,
            &resolved.resolved_subst,
            &PathExprResolver::default(),
            resolved_nested_paths,
        ))
    }
}

fn is_associated_item_or_enum_variant_path(db: &RoverDb, path: &PsiNode<RsPath>) -> bool {
    if path.type_qual(db).is_some() {
        return true;
    }
    let Some(qualifier) = path.path(db) else {
        return false;
    };
    let Some(resolved_qualifier) = qualifier
        .reference(db)
        .and_then(|reference| reference.resolve(db))
    else {
        return false;
    };
    !AnyRsMod::can_cast(resolved_qualifier.raw_kind())
}

pub fn resolve_path_raw(
    db: &RoverDb,
    path: &PsiNode<RsPath>,
    lookup: Option<&ImplLookup>,
    resolve_assoc_items: bool,
) -> Vec<Box<dyn ScopeEntry>> {
    let reference_name = path.reference_name(db);
    collect_resolve_variants_as_scope_entries::<AnyScopeEntry>(
        db,
        reference_name.as_deref(),
        |processor| {
            process_path_resolve_variants(db, lookup, path, false, resolve_assoc_items, processor)
        },
    )
    .into_iter()
    .map(|entry| Box::new(entry) as Box<dyn ScopeEntry>)
    .collect()
}

fn resolve_path(
    db: &RoverDb,
    ctx: &PathResolutionContext,
    path: &PsiNode<RsPath>,
    kind: &RsPathResolveKind,
) -> Vec<RsPathResolveResult<AnyRsElement>> {
    let result = collect_path_resolve_variants(db, ctx, path, |processor| {
        process_path_resolve_variants_path_resolution_context(db, ctx, kind, processor)
    });
    filter_resolve_results(db, path, result)
}

/// In `type A = Foo<T>`, `T` can be either a type or a const argument; types are preferred.
fn filter_resolve_results(
    db: &RoverDb,
    path: &PsiNode<RsPath>,
    result: Vec<RsPathResolveResult<AnyRsElement>>,
) -> Vec<RsPathResolveResult<AnyRsElement>> {
    if result.len() <= 1 {
        return result;
    }
    let is_type_argument = path.parent(db).is_some_and(|parent| {
        RsTypeReference::can_cast(parent.raw_kind())
            && parent
                .parent(db)
                .is_some_and(|it| it.kind() == TYPE_ARGUMENT_LIST)
    });
    if !is_type_argument {
        return result;
    }
    let types: Vec<_> = result
        .iter()
        .filter(|it| it.namespaces.contains_ns(Namespace::Types))
        .cloned()
        .collect();
    if types.is_empty() { result } else { types }
}

/// A type or const generic argument of a path.
#[derive(Debug, Clone)]
enum TypeOrConstArg {
    Type(TypeValue),
    /// An `RsExpr`.
    Const(AnyRsElement),
}

/// The default of a type or const generic parameter.
#[derive(Debug, Clone)]
enum TypeOrConstDefault {
    Type(TypeDefault),
    Const(PsiNode<RsExpr>),
}

/// The generic arguments of `path` for the generic declaration `resolved` (or for
/// `given_generic_parameters` of it).
pub fn path_psi_subst(
    db: &RoverDb,
    path: &PsiNode<RsPath>,
    resolved: &AnyRsElement,
    given_generic_parameters: Option<&[AnyRsElement]>,
) -> RsPsiSubstitution {
    if path.has_cself(db) {
        return RsPsiSubstitution::default();
    }
    let args = path_type_parameters(db, path);

    let generic_parameters: Vec<AnyRsGenericParameter> = match given_generic_parameters {
        Some(parameters) => parameters.iter().filter_map(|it| it.cast()).collect(),
        None => resolved
            .cast::<AnyRsGenericDeclaration>()
            .map(|declaration| declaration.get_generic_parameters(db, true, true, true))
            .unwrap_or_default(),
    };
    let mut lifetime_parameters: Vec<PsiNode<RsLifetimeParameter>> = Vec::new();
    let mut type_or_const_parameters: Vec<AnyRsGenericParameter> = Vec::new();
    for generic in generic_parameters {
        match generic {
            AnyRsGenericParameter::LifetimeParameter(parameter) => {
                lifetime_parameters.push(parameter)
            }
            other => type_or_const_parameters.push(other),
        }
    }

    let parent = path.parent(db);

    // Generic arguments are optional in expression context, e.g.
    // `let a = Foo::<u8>::bar::<u16>();` can be written as `let a = Foo::bar();`
    // if it is possible to infer `u8` and `u16` during type inference
    let are_optional_args = parent.as_ref().is_some_and(|parent| {
        RsExpr::can_cast(parent.raw_kind())
            || parent.kind() == PATH
                && parent
                    .parent(db)
                    .is_some_and(|it| RsExpr::can_cast(it.raw_kind()))
    });

    let lifetime_args = match &args {
        Some(RsPsiPathParameters::InAngles { lifetime_args, .. }) => Some(lifetime_args.as_slice()),
        _ => None,
    };
    let region_subst = associate_subst::<_, _, Infallible>(
        &lifetime_parameters,
        lifetime_args,
        are_optional_args,
        |_| None,
    );

    let type_or_const_arguments: Option<Vec<TypeOrConstArg>> = match &args {
        Some(RsPsiPathParameters::InAngles {
            type_or_const_args, ..
        }) => Some(
            type_or_const_args
                .iter()
                .map(|arg| match arg.cast::<PsiNode<RsTypeReference>>() {
                    Some(type_reference) => {
                        TypeOrConstArg::Type(TypeValue::InAngles(type_reference))
                    }
                    None => TypeOrConstArg::Const(arg.clone()),
                })
                .collect(),
        ),
        Some(RsPsiPathParameters::FnSugar { input_args, .. }) => Some(vec![TypeOrConstArg::Type(
            TypeValue::FnSugar(input_args.clone()),
        )]),
        None => None,
    };

    let type_or_const_subst = associate_subst(
        &type_or_const_parameters,
        type_or_const_arguments.as_deref(),
        are_optional_args,
        |parameter| match parameter {
            AnyRsGenericParameter::TypeParameter(parameter) => {
                let value = parameter.type_reference(db)?;
                let self_ty = bound_self_ty(db, parent.as_ref());
                Some(TypeOrConstDefault::Type(TypeDefault { value, self_ty }))
            }
            AnyRsGenericParameter::ConstParameter(parameter) => {
                parameter.expr(db).map(TypeOrConstDefault::Const)
            }
            AnyRsGenericParameter::LifetimeParameter(_) => None,
        },
    );

    let mut type_subst = FxIndexMap::default();
    let mut const_subst = FxIndexMap::default();
    for (parameter, value) in type_or_const_subst {
        match parameter {
            AnyRsGenericParameter::TypeParameter(parameter) => {
                let value = match value {
                    Value::Present(TypeOrConstArg::Type(value)) => Value::Present(value),
                    Value::DefaultValue(TypeOrConstDefault::Type(value)) => {
                        Value::DefaultValue(value)
                    }
                    Value::RequiredAbsent => Value::RequiredAbsent,
                    Value::OptionalAbsent => Value::OptionalAbsent,
                    Value::Present(TypeOrConstArg::Const(_))
                    | Value::DefaultValue(TypeOrConstDefault::Const(_)) => continue,
                };
                type_subst.insert(parameter, value);
            }
            AnyRsGenericParameter::ConstParameter(parameter) => {
                let value = match value {
                    Value::Present(TypeOrConstArg::Const(value)) => Value::Present(value),
                    Value::DefaultValue(TypeOrConstDefault::Const(value)) => {
                        Value::DefaultValue(value)
                    }
                    Value::RequiredAbsent => Value::RequiredAbsent,
                    Value::OptionalAbsent => Value::OptionalAbsent,
                    Value::Present(TypeOrConstArg::Type(TypeValue::InAngles(value)))
                        if matches!(value.kind(), PATH_TYPE | INFER_TYPE) =>
                    {
                        match AnyRsElement::from_psi_node(value.upcast()) {
                            Some(value) => Value::Present(value),
                            None => continue,
                        }
                    }
                    Value::Present(TypeOrConstArg::Type(_))
                    | Value::DefaultValue(TypeOrConstDefault::Type(_)) => continue,
                };
                const_subst.insert(parameter, value);
            }
            AnyRsGenericParameter::LifetimeParameter(_) => {}
        }
    }

    let mut assoc_types: FxIndexMap<PsiNode<RsTypeAlias>, AssocValue> = FxIndexMap::default();
    if let Some(trait_) = resolved.cast::<PsiNode<RsTraitItem>>() {
        match &args {
            // Iterator<Item=T>
            Some(RsPsiPathParameters::InAngles { assoc, .. }) => {
                for binding in assoc {
                    // `binding.reference.resolve()` can't be used here because resolving of an
                    // assoc type depends on the resolve of the parent path, so it would come
                    // back here and enter an infinite recursion
                    if let Some(assoc_type) = resolve_assoc_type_binding(db, &trait_, binding)
                        && let Some(type_reference) = binding.type_reference(db)
                    {
                        assoc_types.insert(assoc_type, AssocValue::Present(type_reference));
                    }
                }
            }
            // Fn() -> T, AsyncFn() -> T
            Some(RsPsiPathParameters::FnSugar { output_arg, .. }) => {
                let items = path.known_items(db);
                let fn_once = if items.is_async_fn_trait(db, &trait_) {
                    items.async_fn_once(db)
                } else {
                    items.fn_once(db)
                };
                let output_param =
                    fn_once.and_then(|fn_once| fn_once.find_associated_type(db, "Output"));
                if let Some(output_param) = output_param {
                    let value = match output_arg {
                        Some(output_arg) => AssocValue::Present(output_arg.clone()),
                        None => AssocValue::FnSugarImplicitRet,
                    };
                    assoc_types.insert(output_param, value);
                }
            }
            None => {}
        }
    }

    RsPsiSubstitution::new(type_subst, region_subst, const_subst, assoc_types)
}

/// For a path of a trait bound `T: Trait` or `where T: Trait`, the type `T` that the defaults
/// of the trait's type parameters refer to as `Self`.
fn bound_self_ty(db: &RoverDb, path_parent: Option<&PsiNode<RsNode>>) -> Option<Ty> {
    let trait_ref = path_parent?.cast::<RsTraitRef>()?;
    let bound = trait_ref.parent(db)?.cast::<RsBound>()?;
    let polybound = bound.parent(db)?.cast::<RsPolybound>()?;
    let bounds = polybound.parent(db)?.cast::<RsTypeParamBounds>()?;
    let owner = bounds.parent(db)?;
    if let Some(where_pred) = owner.cast::<RsWherePred>() {
        Some(
            where_pred
                .type_reference(db)
                .map_or_else(Ty::unknown, |type_reference| type_reference.raw_type(db)),
        )
    } else {
        owner
            .cast::<RsTypeParameter>()
            .map(|parameter| parameter.declared_type(db))
    }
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
    parameters
        .iter()
        .enumerate()
        .map(|(i, parameter)| {
            let value = match arguments {
                None if are_optional_args => Value::OptionalAbsent,
                Some(arguments) if i < arguments.len() => Value::Present(arguments[i].clone()),
                _ => match default(parameter) {
                    Some(default) => Value::DefaultValue(default),
                    None => Value::RequiredAbsent,
                },
            };
            (parameter.clone(), value)
        })
        .collect()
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
    if let Some(in_angles) = path.type_argument_list(db) {
        let mut lifetime_args = Vec::new();
        let mut type_or_const_args = Vec::new();
        let mut assoc = Vec::new();
        for child in in_angles.stub_children_of_type::<PsiNode<RsNode>>(db) {
            let kind = child.raw_kind();
            if RsTypeReference::can_cast(kind) || RsExpr::can_cast(kind) {
                type_or_const_args.extend(AnyRsElement::from_psi_node(child));
            } else if let Some(lifetime) = child.cast::<RsLifetime>() {
                lifetime_args.push(lifetime);
            } else if let Some(binding) = child.cast::<RsAssocTypeBinding>() {
                assoc.push(binding);
            }
        }
        return Some(RsPsiPathParameters::InAngles {
            lifetime_args,
            type_or_const_args,
            assoc,
        });
    }
    let fn_sugar = path.value_parameter_list(db)?;
    Some(RsPsiPathParameters::FnSugar {
        input_args: fn_sugar
            .value_parameter_list(db)
            .iter()
            .map(|parameter| parameter.type_reference(db))
            .collect(),
        output_arg: path
            .ret_type(db)
            .and_then(|ret_type| ret_type.type_reference(db)),
    })
}

pub fn resolve_assoc_type_binding(
    db: &RoverDb,
    trait_: &PsiNode<RsTraitItem>,
    binding: &PsiNode<RsAssocTypeBinding>,
) -> Option<PsiNode<RsTypeAlias>> {
    let reference_name = binding.path(db).and_then(|path| path.reference_name(db));
    let mut variants = collect_resolve_variants(db, reference_name.as_deref(), |processor| {
        process_assoc_type_variants_rs_trait_item(db, trait_, processor)
    });
    if variants.len() != 1 {
        return None;
    }
    variants.pop()?.cast()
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
        let bound_element = self.advanced_resolve(db).map(|resolved| {
            // Resolve potential `Self` inside `impl`
            match resolved.element.cast::<PsiNode<RsImplItem>>() {
                Some(impl_) if self.path().has_cself(db) => impl_
                    .type_reference(db)
                    .and_then(|type_reference| path_type_path(db, &type_reference))
                    .and_then(|path| path.reference(db))
                    .and_then(|reference| reference.advanced_resolve(db))
                    .unwrap_or(resolved),
                _ => resolved,
            }
        })?;

        // Resolve potential type aliases
        if bound_element.element.kind() == TYPE_ALIAS {
            resolve_through_type_aliases(db, bound_element)
        } else {
            Some(bound_element)
        }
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

/// The path of `type_reference` (with parentheses skipped) if it is a path type.
fn path_type_path(
    db: &RoverDb,
    type_reference: &PsiNode<RsTypeReference>,
) -> Option<PsiNode<RsPath>> {
    type_reference
        .skip_parens(db)
        .cast::<RsPathType>()?
        .path(db)
}

fn resolve_through_type_aliases(
    db: &RoverDb,
    bound_element: BoundElement<AnyRsElement>,
) -> Option<BoundElement<AnyRsElement>> {
    let mut visited = FxHashSet::default();
    visited.insert(bound_element.element.clone());
    let mut base = bound_element;
    while let Some(type_alias) = base.element.cast::<PsiNode<RsTypeAlias>>() {
        let Some(resolved) = type_alias
            .type_reference(db)
            .and_then(|type_reference| path_type_path(db, &type_reference))
            .and_then(|path| path.reference(db))
            .and_then(|reference| reference.advanced_resolve(db))
        else {
            break;
        };
        if !visited.insert(resolved.element.clone()) {
            return None;
        }
        // Stop at `type S<T> = T;`
        if resolved.element.kind() == TYPE_PARAMETER {
            break;
        }
        base = resolved.substitute(&base.subst);
    }
    Some(base)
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
    let resolved_bound_element = reference.advanced_resolve(db)?;

    // 1. Check that the path is resolved to an associated type inside a trait:
    // trait Trait {
    //     type Item;
    // }      //^ resolved here
    let resolved = resolved_bound_element
        .element
        .cast::<PsiNode<RsTypeAlias>>()?;
    if !matches!(resolved.owner(db), RsAbstractableOwner::Trait(_)) {
        return None;
    }

    // 2. Check that the path is a `Self`-qualified path or an explicit type-qualified path:
    //    `Self::Type` or `<Foo as Trait>::Type`
    let element = reference.path();
    let is_self_qualified = element
        .path(db)
        .is_some_and(|qualifier| qualifier.has_cself(db));
    let has_trait_type_qual = element
        .type_qual(db)
        .is_some_and(|type_qual| type_qual.trait_ref(db).is_some());
    if !is_self_qualified && !has_trait_type_qual {
        return None;
    }

    // 3. Try to select a concrete impl for the associated type
    let lookup = ImplLookup::relative_to(db, &element);
    let projection = Ty::new(TyKind::Projection(TyProjection::value_of(
        db,
        resolved.with_default_subst(db),
    )))
    .substitute(&resolved_bound_element.subst);
    let TyKind::Projection(projection) = projection.kind() else {
        return None;
    };
    let selection = lookup.select_strict(&projection.trait_ref(), 0).ok()?;
    let AnyRsTraitOrImpl::ImplItem(impl_) = &selection.impl_ else {
        return None;
    };
    let name = resolved.name(db);
    let element = impl_
        .expanded_members(db)
        .into_iter()
        .find_map(|member| match member {
            AnyRsAbstractable::TypeAlias(type_alias) if type_alias.name(db) == name => {
                Some(type_alias)
            }
            _ => None,
        })?;
    let new_subst = lookup.ctx().fully_resolve_with_origins(&selection.subst);
    NameResolutionTestmarks::TYPE_ALIAS_TO_IMPL.hit();
    Some(BoundElement::with_subst(
        AnyRsElement::from(element),
        new_subst,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn associate_subst_values() {
        let default = |param: &u8| (*param == 2).then_some("default");

        let subst = associate_subst(&[0u8, 1, 2, 3], Some(&["a", "b"]), false, default);
        assert_eq!(
            subst.into_values().collect::<Vec<_>>(),
            [
                Value::Present("a"),
                Value::Present("b"),
                Value::DefaultValue("default"),
                Value::RequiredAbsent,
            ]
        );

        let subst = associate_subst::<_, &str, _>(&[0u8, 2], None, true, default);
        assert_eq!(
            subst.into_values().collect::<Vec<_>>(),
            [Value::OptionalAbsent, Value::OptionalAbsent]
        );

        let subst = associate_subst::<_, &str, _>(&[0u8, 2], None, false, default);
        assert_eq!(
            subst.into_values().collect::<Vec<_>>(),
            [Value::RequiredAbsent, Value::DefaultValue("default")]
        );
    }
}
