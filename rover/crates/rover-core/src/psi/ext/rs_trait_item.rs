//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsTraitItem.kt

use rover_base::icons::{RsIcon, RsIcons};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsImplItem, RsMembers, RsPathType, RsTraitItem, RsTypeAlias};
use rover_syntax::red::SyntaxToken;
use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;

use crate::psi::element::{PsiElement, PsiNode};
use crate::psi::ext::{
    AnyRsAbstractable, PsiElementExt, PsiElementPsiNodeExt, RsAbstractable,
    RsDocAndAttributeOwnerExt, RsElementExt, RsGenericDeclarationExt, RsMembersAbstractablesExt,
    RsMembersExt, RsNamedElement, RsPathExt, RsPolyboundExt, RsTraitOrImpl, RsTraitOrImplExt,
    RsTraitRefExt, RsTypeReferenceExt, RsUnsafetyOwner, RsVisibilityRsVisibilityOwnerExt,
};
use crate::resolve::ref_::RsMacroBodyReferenceDelegateImpl;
use crate::resolve::{KNOWN_DERIVABLE_TRAITS, KnownItemsRsElementExt};
use crate::types::BoundElement;
use crate::types::infer::FoldExt;
use crate::types::substitution::{FxIndexMap, TypeSubstExt};
use crate::types::ty::{Ty, TyTypeParameter};

impl RsUnsafetyOwner for PsiNode<RsTraitItem> {
    fn unsafe_(&self, db: &RoverDb) -> Option<SyntaxToken> {
        self.syntax_node(db).unsafe_()
    }

    fn is_unsafe(&self, db: &RoverDb) -> bool {
        match self.green_stub(db) {
            Some(stub) => stub.is_unsafe(),
            None => self.unsafe_(db).is_some(),
        }
    }
}

impl RsTraitOrImpl for PsiNode<RsTraitItem> {
    fn members(&self, db: &RoverDb) -> Option<PsiNode<RsMembers>> {
        PsiNode::<RsTraitItem>::members(self, db)
    }

    /// The trait itself with no generic arguments.
    fn implemented_trait(&self, _db: &RoverDb) -> Option<BoundElement<PsiNode<RsTraitItem>>> {
        Some(BoundElement::new(self.clone()))
    }

    fn associated_types_transitively(&self, db: &RoverDb) -> Vec<PsiNode<RsTypeAlias>> {
        BoundElement::new(self.clone()).associated_types_transitively(db)
    }
}

pub trait RsTraitItemExt {
    /// The value of `#[lang = "..."]`.
    fn lang_attribute(&self, db: &RoverDb) -> Option<String>;

    /// Whether the trait is the `Sized` lang item.
    fn is_sized_trait(&self, db: &RoverDb) -> bool {
        self.lang_attribute(db).as_deref() == Some("sized")
    }

    /// Whether the trait is an `auto trait`.
    fn is_auto(&self, db: &RoverDb) -> bool;

    /// Whether the trait is a known derivable trait of the standard library whose derive is
    /// hardcoded.
    fn is_known_derivable(&self, db: &RoverDb) -> bool;

    /// The associated type named `name` of the trait or its super traits.
    fn find_associated_type(&self, db: &RoverDb, name: &str) -> Option<PsiNode<RsTypeAlias>>;

    /// The trait with the associated type `assoc_name` bound to `ty`.
    fn subst_assoc_type(
        &self,
        db: &RoverDb,
        assoc_name: &str,
        ty: Option<Ty>,
    ) -> BoundElement<PsiNode<RsTraitItem>>;

    /// The impls of the trait for some type.
    fn search_for_implementations(&self, db: &RoverDb) -> Vec<PsiNode<RsImplItem>>;

    fn icon(&self, db: &RoverDb, flags: u32) -> RsIcon;
}

impl RsTraitItemExt for PsiNode<RsTraitItem> {
    fn lang_attribute(&self, db: &RoverDb) -> Option<String> {
        self.query_attributes(db).lang_attribute(db)
    }

    fn is_auto(&self, db: &RoverDb) -> bool {
        match self.green_stub(db) {
            Some(stub) => stub.is_auto(),
            None => self
                .syntax_node(db)
                .syntax()
                .children_with_tokens()
                .any(|it| it.kind() == SyntaxKind::AUTO.raw()),
        }
    }

    fn is_known_derivable(&self, db: &RoverDb) -> bool {
        let Some(name) = self.name(db) else {
            return false;
        };
        let Some(derivable_trait) = KNOWN_DERIVABLE_TRAITS.get(name.as_str()) else {
            return false;
        };
        if !derivable_trait.should_use_hardcoded_trait_derive() {
            return false;
        }
        derivable_trait
            .find_trait(db, &self.known_items(db))
            .as_ref()
            == Some(self)
    }

    fn find_associated_type(&self, db: &RoverDb, name: &str) -> Option<PsiNode<RsTypeAlias>> {
        self.associated_types_transitively(db)
            .into_iter()
            .find(|it| it.name(db).is_some_and(|it| it == name))
    }

    fn subst_assoc_type(
        &self,
        db: &RoverDb,
        assoc_name: &str,
        ty: Option<Ty>,
    ) -> BoundElement<PsiNode<RsTraitItem>> {
        BoundElement::new(self.clone()).subst_assoc_type(db, assoc_name, ty)
    }

    fn search_for_implementations(&self, db: &RoverDb) -> Vec<PsiNode<RsImplItem>> {
        let mut references = Vec::new();
        for reference in self.search_references(db, None) {
            match reference.downcast_ref::<RsMacroBodyReferenceDelegateImpl>() {
                Some(delegate) => references.extend(delegate.delegates(db)),
                None => references.push(reference),
            }
        }
        references
            .into_iter()
            .filter_map(|it| {
                let parent = it.element().psi().parent(db)?;
                parent.parent(db)?.cast::<RsImplItem>()
            })
            .filter(|it| it.type_reference(db).is_some())
            .collect()
    }

    fn icon(&self, db: &RoverDb, flags: u32) -> RsIcon {
        self.icon_with_visibility(db, flags, RsIcons::TRAIT)
    }
}

/// The bound super traits of a trait: the bounds of the trait and the bounds of `Self` in its
/// where clause, without `?Sized`.
fn super_traits(
    db: &RoverDb,
    trait_: &PsiNode<RsTraitItem>,
) -> Vec<BoundElement<PsiNode<RsTraitItem>>> {
    let where_bounds = trait_
        .where_preds(db)
        .into_iter()
        .filter(|pred| {
            pred.type_reference(db)
                .and_then(|ty| ty.skip_parens(db).cast::<RsPathType>())
                .and_then(|ty| ty.path(db))
                .is_some_and(|path| path.has_cself(db))
        })
        .flat_map(|pred| {
            pred.type_param_bounds(db)
                .map(|bounds| bounds.polybound_list(db))
                .unwrap_or_default()
        });
    let bounds = trait_
        .type_param_bounds(db)
        .map(|bounds| bounds.polybound_list(db))
        .unwrap_or_default()
        .into_iter()
        .chain(where_bounds);
    bounds
        .filter(|it| !it.relaxes_sized(db))
        .filter_map(|it| it.bound(db)?.trait_ref(db)?.resolve_to_bound_trait(db))
        .collect()
}

/// Infers the associated types of `super_trait` from those of `bound_trait` when it declares
/// them.
fn infer_super_trait_assoc(
    db: &RoverDb,
    bound_trait: &BoundElement<PsiNode<RsTraitItem>>,
    super_trait: BoundElement<PsiNode<RsTraitItem>>,
) -> BoundElement<PsiNode<RsTraitItem>> {
    if bound_trait.assoc.is_empty() {
        return super_trait;
    }
    let super_trait_assoc_types = super_trait.element.expanded_members(db).types();
    let mut inferred_assoc: FxIndexMap<_, _> = bound_trait
        .assoc
        .iter()
        .filter(|(key, _)| super_trait_assoc_types.contains(key))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    if inferred_assoc.is_empty() {
        return super_trait;
    }
    inferred_assoc.extend(
        super_trait
            .assoc
            .iter()
            .map(|(key, value)| (key.clone(), value.clone())),
    );
    BoundElement::with_subst_and_assoc(super_trait.element, super_trait.subst, inferred_assoc)
}

pub trait RsTraitItemBoundElementExt {
    /// The trait and its super traits, transitively, with `Self` substituted by `self_ty` and
    /// associated types inferred from those of the trait.
    fn get_flatten_hierarchy(
        &self,
        db: &RoverDb,
        self_ty: Option<&Ty>,
    ) -> Vec<BoundElement<PsiNode<RsTraitItem>>>;

    /// The associated types of the trait and its super traits.
    fn associated_types_transitively(&self, db: &RoverDb) -> Vec<PsiNode<RsTypeAlias>>;

    /// The bound trait with the associated type `assoc_name` bound to `ty`.
    fn subst_assoc_type(
        &self,
        db: &RoverDb,
        assoc_name: &str,
        ty: Option<Ty>,
    ) -> BoundElement<PsiNode<RsTraitItem>>;
}

impl RsTraitItemBoundElementExt for BoundElement<PsiNode<RsTraitItem>> {
    fn get_flatten_hierarchy(
        &self,
        db: &RoverDb,
        self_ty: Option<&Ty>,
    ) -> Vec<BoundElement<PsiNode<RsTraitItem>>> {
        fn dfs(
            db: &RoverDb,
            self_ty: Option<&Ty>,
            bound_trait: BoundElement<PsiNode<RsTraitItem>>,
            visited: &mut FxHashSet<PsiNode<RsTraitItem>>,
            result: &mut Vec<BoundElement<PsiNode<RsTraitItem>>>,
        ) {
            if !visited.insert(bound_trait.element.clone()) {
                return;
            }
            result.push(bound_trait.clone());
            for raw_super_trait in super_traits(db, &bound_trait.element) {
                let super_trait = match self_ty {
                    Some(self_ty) => {
                        let mut self_subst = FxIndexMap::default();
                        self_subst.insert(TyTypeParameter::self_(), self_ty.clone());
                        raw_super_trait.substitute(&self_subst.to_type_subst())
                    }
                    None => raw_super_trait,
                };
                let super_trait = infer_super_trait_assoc(db, &bound_trait, super_trait);
                dfs(
                    db,
                    self_ty,
                    super_trait.substitute(&bound_trait.subst),
                    visited,
                    result,
                );
            }
        }

        let mut result = Vec::new();
        dfs(
            db,
            self_ty,
            self.clone(),
            &mut FxHashSet::default(),
            &mut result,
        );
        result
    }

    fn associated_types_transitively(&self, db: &RoverDb) -> Vec<PsiNode<RsTypeAlias>> {
        self.get_flatten_hierarchy(db, None)
            .into_iter()
            .flat_map(|it| it.element.expanded_members(db).types())
            .collect()
    }

    fn subst_assoc_type(
        &self,
        db: &RoverDb,
        assoc_name: &str,
        ty: Option<Ty>,
    ) -> BoundElement<PsiNode<RsTraitItem>> {
        let assoc_type = self.element.find_associated_type(db, assoc_name);
        let assoc = match (assoc_type, ty) {
            (Some(assoc_type), Some(ty)) => {
                let mut assoc = (*self.assoc).clone();
                assoc.insert(assoc_type, ty);
                assoc
            }
            _ => (*self.assoc).clone(),
        };
        BoundElement::with_subst_and_assoc(self.element.clone(), self.subst.clone(), assoc)
    }
}

/// The members of a trait declared, implemented and missing in an impl of the trait.
#[derive(Debug, Clone)]
pub struct TraitImplementationInfo {
    pub trait_: PsiNode<RsTraitItem>,
    pub trait_name: SmolStr,
    /// The trait members that exist after cfg expansion.
    pub declared: Vec<AnyRsAbstractable>,
    implemented: Vec<AnyRsAbstractable>,
    pub declared_by_name_and_type: FxHashMap<(SmolStr, SyntaxKind), AnyRsAbstractable>,
    pub implemented_by_name_and_type: FxHashMap<(SmolStr, SyntaxKind), AnyRsAbstractable>,
    /// The abstract trait members the impl does not implement.
    pub missing_implementations: Vec<AnyRsAbstractable>,
    /// The abstract trait members the impl implements.
    pub already_implemented: Vec<AnyRsAbstractable>,
}

impl TraitImplementationInfo {
    /// The info for an impl of a trait, `None` if the trait has no name or one of them has no
    /// members.
    pub fn create(
        db: &RoverDb,
        trait_: &PsiNode<RsTraitItem>,
        impl_: &PsiNode<RsImplItem>,
    ) -> Option<TraitImplementationInfo> {
        let trait_name = trait_.name(db)?;
        let trait_members = trait_.members(db)?;
        let impl_members = impl_.members(db)?;

        let declared: Vec<_> = abstractable(db, &trait_members)
            .into_iter()
            .filter(|it| it.exists_after_expansion_self(db))
            .collect();
        let implemented = abstractable(db, &impl_members);
        let declared_by_name_and_type = by_name_and_type(db, &declared);
        let implemented_by_name_and_type = by_name_and_type(db, &implemented);

        let (already_implemented, missing_implementations) = declared
            .iter()
            .filter(|it| it.is_abstract(db))
            .cloned()
            .partition(|it| implemented_by_name_and_type.contains_key(&key_of(db, it)));

        Some(TraitImplementationInfo {
            trait_: trait_.clone(),
            trait_name,
            declared,
            implemented,
            declared_by_name_and_type,
            implemented_by_name_and_type,
            missing_implementations,
            already_implemented,
        })
    }

    pub fn implemented(&self) -> &[AnyRsAbstractable] {
        &self.implemented
    }
}

/// The named expanded members of `members`.
fn abstractable(db: &RoverDb, members: &PsiNode<RsMembers>) -> Vec<AnyRsAbstractable> {
    members
        .expanded_members(db)
        .into_iter()
        .filter(|it| it.name(db).is_some())
        .collect()
}

fn key_of(db: &RoverDb, element: &AnyRsAbstractable) -> (SmolStr, SyntaxKind) {
    let name = element
        .name(db)
        .expect("invariant: abstractables are filtered by name");
    (name, element.element_type())
}

fn by_name_and_type(
    db: &RoverDb,
    elements: &[AnyRsAbstractable],
) -> FxHashMap<(SmolStr, SyntaxKind), AnyRsAbstractable> {
    elements
        .iter()
        .map(|it| (key_of(db, it), it.clone()))
        .collect()
}
