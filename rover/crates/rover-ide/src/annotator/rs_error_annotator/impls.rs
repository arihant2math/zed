//! Errors of `impl` blocks: missing supertrait impls, orphan rules, forbidden and conflicting impls.

use indexmap::IndexMap;
use rover_base::bundle::RsBundle;
use rover_base::openapiext::utils::is_unit_test_mode;
use rover_base::text::TextRange;
use rover_core::lang_core::compiler_feature::{CompilerFeature, FeatureAvailability};
use rover_core::macros::macro_expansion_manager::{MacroExpansionMode, macro_expansion_manager};
use rover_core::presentation::rs_psi_renderer::{
    PsiRenderingOptions, RsPsiRendererExt, TypeSubstitutingPsiRenderer,
};
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode};
use rover_core::psi::ext::*;
use rover_core::resolve::known_items::KnownItemsRsElementExt;
use rover_core::types::extensions::{ExtensionsRsElementExt, ExtensionsRsTypeReferenceExt};
use rover_core::types::infer::FoldExt;
use rover_core::types::substitution::{Substitution, TypeSubstExt};
use rover_core::types::trait_ref::TraitRef;
use rover_core::types::ty::{Ty, TyKind, TyTypeParameter};
use rover_core::utils::rs_diagnostic::{QuickFixWithRange, RsDiagnostic, RsDiagnosticKind};
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsImplItem, RsTraitItem, RsTraitRef};
use rover_syntax::ptr::NodeKey;
use rover_syntax::red::SyntaxElement;
use smol_str::SmolStr;

use crate::fixes::add_missing_supertrait_impl_fix::AddMissingSupertraitImplFix;
use crate::framework::annotator::ide_fix;

use super::{Checker, is_fn_like_trait};

impl Checker<'_, '_> {
    pub(super) fn check_impl(&mut self, impl_: &PsiNode<RsImplItem>) {
        let db = self.db;
        self.check_impl_for_non_adt_error(impl_);
        self.check_const_trait_impl(impl_);
        self.check_inherent_impl_same_crate(impl_);
        self.check_impl_dyn_auto_trait(impl_);
        let Some(trait_ref) = impl_.trait_ref(db) else {
            return;
        };
        let Some(trait_) = trait_ref.resolve_to_trait(db) else {
            return;
        };
        self.check_forbidden_impl(&trait_ref, &trait_);
        self.check_impl_drop_for_non_adt_error(impl_, &trait_ref, &trait_);
        self.check_super_trait_implemented(impl_, &trait_);
        self.check_impl_both_copy_and_drop_for_impl(impl_, &trait_);
        self.check_trait_impl_orphan_rules(impl_);
        self.check_impl_for_copy(impl_, &trait_);
        self.check_impl_fn_family_trait(&trait_ref, &trait_);
        let Some(trait_name) = trait_.name(db) else {
            return;
        };

        let may_dangle = impl_
            .type_parameters(db)
            .iter()
            .any(|it| it.query_attributes(db).has_atom_attribute(db, "may_dangle"))
            || impl_
                .lifetime_parameters(db)
                .iter()
                .any(|it| it.query_attributes(db).has_atom_attribute(db, "may_dangle"));
        let attr_requiring_unsafe_impl = may_dangle.then_some("may_dangle");

        let impl_is_unsafe = RsUnsafetyOwner::is_unsafe(impl_, db);
        let trait_is_unsafe = RsUnsafetyOwner::is_unsafe(&trait_, db);
        let is_negative = impl_.syntax_node(db).excl().is_some();
        let trait_ref_key = trait_ref.node_key();
        let kind = if impl_is_unsafe && is_negative {
            Some(RsDiagnosticKind::UnsafeNegativeImplementationError)
        } else if impl_is_unsafe && !trait_is_unsafe && attr_requiring_unsafe_impl.is_none() {
            Some(RsDiagnosticKind::UnsafeTraitImplError { trait_name })
        } else if !impl_is_unsafe && trait_is_unsafe && !is_negative {
            Some(RsDiagnosticKind::TraitMissingUnsafeImplError { trait_name })
        } else if !impl_is_unsafe && !trait_is_unsafe && !is_negative {
            attr_requiring_unsafe_impl.map(|attr| {
                RsDiagnosticKind::TraitMissingUnsafeImplAttributeError {
                    attr_requiring_unsafe_impl: SmolStr::new_static(attr),
                }
            })
        } else {
            None
        };
        if let Some(kind) = kind {
            self.add(RsDiagnostic::new(trait_ref_key, kind));
        }
    }

    fn check_super_trait_implemented(
        &mut self,
        impl_: &PsiNode<RsImplItem>,
        trait_: &PsiNode<RsTraitItem>,
    ) {
        let db = self.db;
        if !is_unit_test_mode()
            && !matches!(
                macro_expansion_manager(db).macro_expansion_mode(db),
                MacroExpansionMode::New { .. }
            )
        {
            return;
        }

        let Some(trait_ref) = impl_.trait_ref(db) else {
            return;
        };
        let Some(type_ref) = impl_.type_reference(db) else {
            return;
        };
        let type_ = type_ref.norm_type(db);
        // If the type is not fully known, another error is reported, like E0412
        if type_.contains_ty_of_class(Ty::is_unknown) {
            return;
        }
        let Some(supertraits) = trait_.type_param_bounds(db).map(|bounds| {
            bounds
                .polybound_list(db)
                .into_iter()
                .filter_map(|it| it.bound(db))
                .collect::<Vec<_>>()
        }) else {
            return;
        };
        let lookup = impl_.impl_lookup(db);

        let mut self_subst = IndexMap::default();
        self_subst.insert(TyTypeParameter::self_(), type_.clone());
        let self_subst = self_subst.to_type_subst();
        let substitution = &impl_
            .implemented_trait(db)
            .map(|it| it.subst)
            .unwrap_or_else(Substitution::empty)
            .substitute_in_values(&self_subst)
            + &self_subst;
        let mut fix_registered = false;

        for bound in supertraits {
            let Some(required_trait) = bound.trait_ref(db) else {
                continue;
            };
            let Some(bound_trait) = required_trait.resolve_to_bound_trait(db) else {
                continue;
            };
            let locally_bound_trait = lookup.ctx().fully_normalize_associated_types_in(
                &lookup,
                &bound_trait.substitute(&substitution),
            );
            if locally_bound_trait.contains_ty_of_class(Ty::is_unknown) {
                continue;
            }

            let can_select =
                lookup.can_select(&TraitRef::new(type_.clone(), locally_bound_trait), 0);
            if !can_select {
                let missing_trait = TypeSubstitutingPsiRenderer::new(
                    PsiRenderingOptions {
                        short_paths: false,
                        ..PsiRenderingOptions::default()
                    },
                    substitution.clone(),
                )
                .render_trait_ref(db, &required_trait);
                let fix = if fix_registered {
                    None
                } else {
                    fix_registered = true;
                    let start = impl_
                        .syntax_node(db)
                        .impl_()
                        .map_or_else(|| impl_.text_range().start(), |it| it.text_range().start());
                    let range = TextRange::new(start, type_ref.text_range().end());
                    Some(QuickFixWithRange::new(
                        ide_fix(AddMissingSupertraitImplFix::new(impl_.clone())),
                        Some(range),
                    ))
                };
                self.add(RsDiagnostic::new(
                    trait_ref.node_key(),
                    RsDiagnosticKind::SuperTraitIsNotImplemented {
                        element: trait_ref.clone(),
                        type_: type_.clone(),
                        missing_trait: missing_trait.into(),
                        fix,
                    },
                ));
            }
        }
    }

    /// E0118: Can impl only `struct`s, `enum`s and `union`s (when not implementing a trait)
    fn check_impl_for_non_adt_error(&mut self, impl_: &PsiNode<RsImplItem>) {
        let db = self.db;
        if impl_.syntax_node(db).for_().is_some() {
            return;
        }
        let Some(type_ref) = impl_.type_reference(db) else {
            return;
        };
        if type_ref.skip_parens(db).kind() == SyntaxKind::TRAIT_TYPE {
            return;
        }
        let type_ = type_ref.raw_type(db);
        if impl_.query_attributes(db).lang_attribute(db).is_some() {
            // There are special rules for #[lang] items, see
            // https://doc.rust-lang.org/unstable-book/language-features/lang-items.html
            return;
        }
        if !matches!(
            type_.kind(),
            TyKind::Adt(_) | TyKind::TraitObject(_) | TyKind::Unknown
        ) {
            self.add(RsDiagnostic::new(
                type_ref.node_key(),
                RsDiagnosticKind::ImplForNonAdtError,
            ));
        }
    }

    fn check_const_trait_impl(&mut self, impl_: &PsiNode<RsImplItem>) {
        let Some(const_) = impl_.syntax_node(self.db).const_() else {
            return;
        };
        self.check_feature(
            CompilerFeature::const_trait_impl(),
            SyntaxElement::Token(const_),
            &RsBundle::message("const.trait.impls", &[]),
        );
    }

    /// E0322: Explicit impls for the `Sized` trait are not permitted
    /// E0328: Explicit impls for the `Unsize` trait are not permitted
    fn check_forbidden_impl(
        &mut self,
        trait_ref: &PsiNode<RsTraitRef>,
        trait_: &PsiNode<RsTraitItem>,
    ) {
        let db = self.db;
        let items = trait_.known_items(db);
        if items.sized(db).as_ref() == Some(trait_) {
            self.add(RsDiagnostic::new(
                trait_ref.node_key(),
                RsDiagnosticKind::ImplSizedError,
            ));
        }
        if items.unsize(db).as_ref() == Some(trait_) {
            self.add(RsDiagnostic::new(
                trait_ref.node_key(),
                RsDiagnosticKind::ImplUnsizeError,
            ));
        }
    }

    /// E0120: Drop can be only implemented by structs and enums
    fn check_impl_drop_for_non_adt_error(
        &mut self,
        impl_: &PsiNode<RsImplItem>,
        trait_ref: &PsiNode<RsTraitRef>,
        trait_: &PsiNode<RsTraitItem>,
    ) {
        let db = self.db;
        if trait_.known_items(db).drop(db).as_ref() != Some(trait_) {
            return;
        }
        let is_adt_or_unknown = impl_
            .type_reference(db)
            .is_none_or(|it| matches!(it.norm_type(db).kind(), TyKind::Adt(_)));
        if is_adt_or_unknown {
            return;
        }
        self.add(RsDiagnostic::new(
            trait_ref.node_key(),
            RsDiagnosticKind::ImplDropForNonAdtError,
        ));
    }

    fn check_impl_both_copy_and_drop_for_impl(
        &mut self,
        impl_: &PsiNode<RsImplItem>,
        trait_: &PsiNode<RsTraitItem>,
    ) {
        let db = self.db;
        let Some(self_ty) = impl_.type_reference(db).map(|it| it.norm_type(db)) else {
            return;
        };
        let Some(trait_ref) = impl_.trait_ref(db) else {
            return;
        };
        self.check_impl_both_copy_and_drop(&self_ty, trait_ref.node_key(), trait_);
    }

    pub(super) fn check_impl_both_copy_and_drop_for_attr(&mut self, attr: &AnyRsAttr) {
        let db = self.db;
        // `#[derive(std::marker::Copy)]` is not supported
        let Some(derive_copy) = attr
            .meta_item(db)
            .and_then(|it| it.meta_item_args(db))
            .and_then(|args| {
                args.meta_item_list(db)
                    .into_iter()
                    .find(|it| it.name(db).as_deref() == Some("Copy"))
            })
        else {
            return;
        };
        let Some(self_type) = attr
            .parent(db)
            .and_then(AnyRsStructOrEnumItemElement::from_psi_node)
            .map(|it| it.declared_type(db))
        else {
            return;
        };
        let Some(copy) = attr.known_items(db).copy(db) else {
            return;
        };
        self.check_impl_both_copy_and_drop(&self_type, derive_copy.node_key(), &copy);
    }

    /// E0184: Cannot implement both Copy and Drop
    fn check_impl_both_copy_and_drop(
        &mut self,
        self_: &Ty,
        element: NodeKey,
        trait_: &PsiNode<RsTraitItem>,
    ) {
        let db = self.db;
        let items = trait_.known_items(db);
        let opposite_trait = if items.drop(db).as_ref() == Some(trait_) {
            items.copy(db)
        } else if items.copy(db).as_ref() == Some(trait_) {
            items.drop(db)
        } else {
            None
        };
        let Some(opposite_trait) = opposite_trait else {
            return;
        };
        let lookup = trait_.impl_lookup(db);
        let opposite = opposite_trait.with_subst(db, &[]);
        if !lookup.can_select(&TraitRef::new(self_.clone(), opposite), 0) {
            return;
        }
        self.add(RsDiagnostic::new(
            element,
            RsDiagnosticKind::ImplBothCopyAndDropError,
        ));
    }

    /// E0116: Cannot define inherent `impl` for a type outside the crate where the type is
    /// defined
    fn check_inherent_impl_same_crate(&mut self, impl_: &PsiNode<RsImplItem>) {
        let db = self.db;
        // Trait impls are checked in `check_trait_impl_orphan_rules`
        if impl_.trait_ref(db).is_some() {
            return;
        }
        let Some(type_reference) = impl_.type_reference(db) else {
            return;
        };
        let element = match type_reference.raw_type(db).kind() {
            TyKind::Adt(adt) => adt.item.psi(),
            TyKind::TraitObject(trait_object) => {
                if !trait_object.has_non_auto_trait(db) {
                    return;
                }
                let Some(base_trait) = trait_object.base_trait(db) else {
                    return;
                };
                base_trait.upcast()
            }
            _ => return,
        };
        if *impl_.containing_crate(db) != *element.containing_crate(db) {
            self.add(RsDiagnostic::new(
                type_reference.node_key(),
                RsDiagnosticKind::InherentImplDifferentCrateError,
            ));
        }
    }

    fn check_impl_dyn_auto_trait(&mut self, impl_: &PsiNode<RsImplItem>) {
        let db = self.db;
        if impl_.trait_ref(db).is_some() {
            return;
        }
        let Some(type_ref) = impl_.type_reference(db) else {
            return;
        };
        let type_ = type_ref.raw_type(db);
        let TyKind::TraitObject(trait_object) = type_.kind() else {
            return;
        };
        if trait_object.has_non_auto_trait(db) || trait_object.has_unresolved_bound {
            return;
        }
        self.add(RsDiagnostic::new(
            type_ref.node_key(),
            RsDiagnosticKind::CannotImplForDynAutoTraitError,
        ));
    }

    /// E0117: Only traits defined in the current crate can be implemented for arbitrary types
    fn check_trait_impl_orphan_rules(&mut self, impl_: &PsiNode<RsImplItem>) {
        let db = self.db;
        let impl_containing_crate = impl_.containing_crate(db);
        let is_same_crate = |it: &AnyRsElement| *it.containing_crate(db) == *impl_containing_crate;
        if !check_orphan_rules(db, impl_, &is_same_crate) {
            let Some(trait_ref) = impl_.trait_ref(db) else {
                return;
            };
            self.add(RsDiagnostic::new(
                trait_ref.node_key(),
                RsDiagnosticKind::TraitImplOrphanRulesError,
            ));
        }
    }

    fn check_impl_for_copy(&mut self, impl_: &PsiNode<RsImplItem>, trait_: &PsiNode<RsTraitItem>) {
        let db = self.db;
        if trait_.known_items(db).copy(db).as_ref() != Some(trait_) {
            return;
        }
        let Some(type_) = impl_.type_reference(db) else {
            return;
        };
        let ty = type_.norm_type(db);
        // It is ok to impl Copy for ADTs, and other types get a different error than E0206
        let allowed = ty.is_primitive()
            || match ty.kind() {
                TyKind::Adt(_) | TyKind::Unknown | TyKind::Array(_) | TyKind::Pointer(_) => true,
                TyKind::Reference(reference) => !reference.mutability.is_mut(),
                _ => false,
            };
        if allowed {
            return;
        }
        self.add(RsDiagnostic::new(
            type_.node_key(),
            RsDiagnosticKind::ImplCopyForWrongTypeError,
        ));
    }

    fn check_impl_fn_family_trait(
        &mut self,
        trait_ref: &PsiNode<RsTraitRef>,
        trait_: &PsiNode<RsTraitItem>,
    ) {
        let db = self.db;
        if is_fn_like_trait(db, trait_)
            && CompilerFeature::unboxed_closures().availability(db, trait_ref)
                != FeatureAvailability::Available
        {
            self.add(RsDiagnostic::new(
                trait_ref.node_key(),
                RsDiagnosticKind::ManualImplementationOfFnTraitError {
                    fn_type: trait_.name(db).unwrap_or_default(),
                },
            ));
        }
    }
}
