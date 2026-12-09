//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/navigation/goto/RsTargetElementEvaluator.kt

use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsBinaryExpr, RsBinaryOp, RsMethodCall, RsPath};
use rover_syntax::red::SyntaxToken;

use rover_core::macros::RsExpandedElementSyntaxTokenExt;
use rover_core::psi::AttrCache;
use rover_core::psi::element::{
    AnyRsElement, AnyRsNamedElement, FromPsiNode, PsiElement, PsiNode, RsNode,
};
use rover_core::psi::ext::{
    AnyRsAbstractable, RsAbstractableExt, RsAbstractableOwner, RsMethodOrFieldExt,
    RsNameIdentifierOwner, RsReferenceElement, RsStructOrEnumItemElementExt,
};
use rover_core::resolve::ref_::rs_attribute_proc_macro_reference_impl::RsAttributeProcMacroReferenceImpl;
use rover_core::resolve::ref_::rs_derive_trait_reference_impl::RsDeriveTraitReferenceImpl;
use rover_core::resolve::ref_::rs_macro_path_reference_impl::RsMacroPathReferenceImpl;
use rover_core::resolve::ref_::rs_pat_binding_reference_impl::RsPatBindingReferenceImpl;
use rover_core::resolve::ref_::rs_path_reference_impl::{
    RsPathReferenceImpl, RsPathReferenceImplExt,
};
use rover_core::resolve::ref_::rs_reference::RsReference;
use rover_core::types::ExtensionsRsExprExt;
use rover_core::types::ty::{AnyRsStructOrEnumItemElement, TyKind};

use crate::navigation::goto::rs_go_to_declaration_running_service::RsGoToDeclarationRunningService;

/// Customizes how the elements a navigation action works on are determined from references and
/// name identifiers, IntelliJ's `TargetElementEvaluatorEx2`.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsTargetElementEvaluator;

impl RsTargetElementEvaluator {
    /// A flag of [`RsTargetElementEvaluator::get_element_by_reference`]: the element a name
    /// identifier belongs to is an acceptable target.
    pub const ELEMENT_NAME_ACCEPTED: u32 = 0x02;

    /// Allows to intercept the resolution of `reference`.
    ///
    /// `None` means "use the default logic", i.e. resolve the reference.
    pub fn get_element_by_reference(
        &self,
        db: &RoverDb,
        reference: &dyn RsReference,
        flags: u32,
    ) -> Option<AnyRsElement> {
        if reference.is::<RsPatBindingReferenceImpl>() && flags & Self::ELEMENT_NAME_ACCEPTED != 0 {
            return Some(reference.element());
        }

        if let Some(resolved) = try_resolve_type_alias_to_impl(db, reference) {
            return Some(resolved);
        }

        if !RsGoToDeclarationRunningService::get_instance(db).is_go_to_declaration_action() {
            return None;
        }

        self.try_resolve_to_derive_meta_item(db, reference)
    }

    /// Resolves the reference to the `#[derive(...)]` meta item that derives the trait the
    /// reference resolves a member of.
    fn try_resolve_to_derive_meta_item(
        &self,
        db: &RoverDb,
        reference: &dyn RsReference,
    ) -> Option<AnyRsElement> {
        let target = AnyRsAbstractable::from_psi_node(reference.resolve(db)?.psi())?;
        let RsAbstractableOwner::Trait(trait_) = target.owner(db) else {
            return None;
        };
        let element = reference.element();
        let item = if let Some(path) = element.cast::<PsiNode<RsPath>>() {
            let resolved = PsiNode::<RsPath>::path(&path, db)?
                .reference(db)?
                .deep_resolve(db)?;
            AnyRsStructOrEnumItemElement::from_psi_node(resolved.psi())?
        } else {
            let receiver = if let Some(method_call) = element.cast::<PsiNode<RsMethodCall>>() {
                method_call.parent_dot_expr(db).expr(db)?.type_(db)
            } else if let Some(binary_op) = element.cast::<PsiNode<RsBinaryOp>>() {
                binary_op
                    .parent(db)?
                    .cast::<RsBinaryExpr>()?
                    .left(db)?
                    .type_(db)
            } else {
                return None;
            };
            match receiver.kind() {
                TyKind::Adt(adt) => adt.item.clone(),
                _ => return None,
            }
        };

        let meta_item = item.derived_traits_to_meta_items(db).get(&trait_)?.clone();
        Some(AnyRsElement::MetaItem(meta_item))
    }

    /// The named element `element` is the name identifier of, also when the element is
    /// expanded from a macro call.
    ///
    /// `None` means "use the default logic".
    pub fn get_named_element(&self, db: &RoverDb, element: &SyntaxToken) -> Option<AnyRsElement> {
        let kind = element.kind();
        if kind != SyntaxKind::IDENTIFIER.raw() && kind != SyntaxKind::QUOTE_IDENTIFIER.raw() {
            return None;
        }
        let delegate = element
            .find_expansion_elements(db, &AttrCache::NoCache)?
            .into_iter()
            .next()?;
        let delegate_parent = PsiNode::new(RsNode::from(delegate.parent()?));
        let named = AnyRsNamedElement::from_psi_node(delegate_parent.clone())?;
        (name_identifier(db, &named).as_ref() == Some(&delegate))
            .then(|| AnyRsElement::from_psi_node(delegate_parent))
            .flatten()
    }
}

fn try_resolve_type_alias_to_impl(
    db: &RoverDb,
    reference: &dyn RsReference,
) -> Option<AnyRsElement> {
    if let Some(reference) = reference.downcast_ref::<RsPathReferenceImpl>() {
        reference.try_resolve_type_alias_to_impl(db)
    } else if let Some(reference) = reference.downcast_ref::<RsMacroPathReferenceImpl>() {
        reference.try_resolve_type_alias_to_impl(db)
    } else if let Some(reference) = reference.downcast_ref::<RsDeriveTraitReferenceImpl>() {
        reference.try_resolve_type_alias_to_impl(db)
    } else if let Some(reference) = reference.downcast_ref::<RsAttributeProcMacroReferenceImpl>() {
        reference.try_resolve_type_alias_to_impl(db)
    } else {
        None
    }
}

/// The name identifier of `element` if it is an `RsNameIdentifierOwner`.
fn name_identifier(db: &RoverDb, element: &AnyRsNamedElement) -> Option<SyntaxToken> {
    match element {
        AnyRsNamedElement::File(_) | AnyRsNamedElement::TypeReferenceCodeFragmentElement(_) => None,
        AnyRsNamedElement::Lifetime(it) => it.name_identifier(db),
        AnyRsNamedElement::SelfParameter(it) => it.name_identifier(db),
        AnyRsNamedElement::LifetimeParameter(it) => it.name_identifier(db),
        AnyRsNamedElement::TypeParameter(it) => it.name_identifier(db),
        AnyRsNamedElement::ConstParameter(it) => it.name_identifier(db),
        AnyRsNamedElement::Function(it) => it.name_identifier(db),
        AnyRsNamedElement::PatBinding(it) => it.name_identifier(db),
        AnyRsNamedElement::Constant(it) => it.name_identifier(db),
        AnyRsNamedElement::Alias(it) => it.name_identifier(db),
        AnyRsNamedElement::ExternCrateItem(it) => it.name_identifier(db),
        AnyRsNamedElement::ModItem(it) => it.name_identifier(db),
        AnyRsNamedElement::ModDeclItem(it) => it.name_identifier(db),
        AnyRsNamedElement::StructItem(it) => it.name_identifier(db),
        AnyRsNamedElement::EnumItem(it) => it.name_identifier(db),
        AnyRsNamedElement::EnumVariant(it) => it.name_identifier(db),
        AnyRsNamedElement::NamedFieldDecl(it) => it.name_identifier(db),
        AnyRsNamedElement::TraitItem(it) => it.name_identifier(db),
        AnyRsNamedElement::TraitAlias(it) => it.name_identifier(db),
        AnyRsNamedElement::TypeAlias(it) => it.name_identifier(db),
        AnyRsNamedElement::LabelDecl(it) => it.name_identifier(db),
        AnyRsNamedElement::Macro(it) => it.name_identifier(db),
        AnyRsNamedElement::MacroBinding(it) => it.name_identifier(db),
        AnyRsNamedElement::Macro2(it) => it.name_identifier(db),
    }
}
