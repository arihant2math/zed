//! Errors of attributes: unknown derives, misplaced `#[start]` and `#[inline]`.

use rover_base::bundle::RsBundle;
use rover_core::lang_core::compiler_feature::CompilerFeature;
use rover_core::psi::builtin_attributes::RS_BUILTIN_ATTRIBUTES;
use rover_core::psi::element::{FromPsiNode, PsiElement, PsiNode};
use rover_core::psi::ext::*;
use rover_core::resolve::namespace::MACROS;
use rover_core::types::extensions::ExtensionsRsTypeReferenceExt;
use rover_core::types::ty::{Mutability, Ty, TyInteger, TyKind, TyPointer};
use rover_core::utils::rs_diagnostic::{InvalidStartAttrError, RsDiagnostic, RsDiagnosticKind};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsFunction;

use crate::framework::annotator::token_key;

use super::{Checker, node_element};

impl Checker<'_, '_> {
    pub(super) fn check_attr(&mut self, attr: &AnyRsAttr) {
        self.check_derive_attribute(attr);
        self.check_inline_attr(attr);

        let owner = attr.owner(self.db);
        if !matches!(owner, Some(AnyRsDocAndAttributeOwner::Function(_))) {
            self.check_start_attribute(attr);
        }
    }

    fn check_derive_attribute(&mut self, attr: &AnyRsAttr) {
        let db = self.db;
        if !is_builtin_with_name(db, attr, "derive") {
            return;
        }

        let owner_is_adt = attr
            .owner(db)
            .is_some_and(|it| AnyRsStructOrEnumItemElement::from_psi_node(it.psi()).is_some());
        if owner_is_adt {
            self.check_impl_both_copy_and_drop_for_attr(attr);
        } else {
            self.add(RsDiagnostic::new(
                attr.node_key(),
                RsDiagnosticKind::DeriveAttrUnsupportedItem {
                    element: attr.psi(),
                },
            ));
        }
    }

    /// E0132: Invalid `start` attribute
    pub(super) fn check_start_attribute(&mut self, attr: &AnyRsAttr) {
        let db = self.db;
        let Some(meta_item) = attr.meta_item(db) else {
            return;
        };
        if meta_item.name(db).as_deref() != Some("start") {
            return;
        }

        self.check_feature(
            CompilerFeature::start(),
            node_element(&meta_item, db),
            &RsBundle::message("start.function", &[]),
        );

        match attr.owner(db) {
            Some(AnyRsDocAndAttributeOwner::Function(owner)) => {
                let identifier_key = owner
                    .syntax_node(db)
                    .identifier()
                    .map_or_else(|| owner.node_key(), |it| token_key(&it));
                // Check if the signature matches `fn(isize, *const *const u8) -> isize`
                let params = owner.value_parameters(db);
                if !is_isize(&owner.norm_return_type(db)) {
                    let element = owner
                        .ret_type(db)
                        .and_then(|it| it.type_reference(db))
                        .map_or(identifier_key, |it| it.node_key());
                    self.add(RsDiagnostic::new(
                        element,
                        RsDiagnosticKind::InvalidStartAttrError(
                            InvalidStartAttrError::ReturnMismatch,
                        ),
                    ));
                }
                if params.len() != 2 {
                    self.add(RsDiagnostic::new(
                        identifier_key,
                        RsDiagnosticKind::InvalidStartAttrError(
                            InvalidStartAttrError::InvalidParam { num: -1 },
                        ),
                    ));
                    // Specific parameter types are not checked if the parameter count is
                    // invalid, so that the user is not overloaded with errors
                    return;
                }
                let first_type = params[0].type_reference(db);
                if !first_type
                    .as_ref()
                    .is_some_and(|it| is_isize(&it.norm_type(db)))
                {
                    let element =
                        first_type.map_or_else(|| params[0].node_key(), |it| it.node_key());
                    self.add(RsDiagnostic::new(
                        element,
                        RsDiagnosticKind::InvalidStartAttrError(
                            InvalidStartAttrError::InvalidParam { num: 0 },
                        ),
                    ));
                }
                let expected_second = Ty::from(TyPointer::new(
                    Ty::from(TyPointer::new(
                        Ty::integer(TyInteger::U8),
                        Mutability::Immutable,
                    )),
                    Mutability::Immutable,
                ));
                if let Some(second_type) = params[1].type_reference(db)
                    && !second_type
                        .norm_type(db)
                        .is_equivalent_to(Some(&expected_second))
                {
                    self.add(RsDiagnostic::new(
                        second_type.node_key(),
                        RsDiagnosticKind::InvalidStartAttrError(
                            InvalidStartAttrError::InvalidParam { num: 1 },
                        ),
                    ));
                }
            }
            _ => {
                let element = meta_item
                    .path(db)
                    .and_then(|it| it.reference_name_element(db))
                    .map_or_else(|| meta_item.node_key(), |it| token_key(&it));
                self.add(RsDiagnostic::new(
                    element,
                    RsDiagnosticKind::InvalidStartAttrError(InvalidStartAttrError::InvalidOwner),
                ));
            }
        }
    }

    /// E0518: Inline attribute is allowed only on functions
    fn check_inline_attr(&mut self, attr: &AnyRsAttr) {
        let db = self.db;
        let Some(meta_item) = attr.meta_item(db) else {
            return;
        };
        if meta_item.name(db).as_deref() != Some("inline") {
            return;
        }

        let owner = attr.owner(db);
        if !matches!(
            owner,
            Some(AnyRsDocAndAttributeOwner::Function(_) | AnyRsDocAndAttributeOwner::LambdaExpr(_))
        ) {
            let element = meta_item
                .path(db)
                .and_then(|it| it.reference_name_element(db))
                .map_or_else(|| meta_item.node_key(), |it| token_key(&it));
            self.add(RsDiagnostic::new(
                element,
                RsDiagnosticKind::IncorrectlyPlacedInlineAttr { attr: attr.psi() },
            ));
        }
    }
}

fn is_isize(ty: &Ty) -> bool {
    matches!(ty.kind(), TyKind::Integer(TyInteger::ISize, _))
}

fn is_builtin_with_name(db: &RoverDb, attr: &AnyRsAttr, target: &str) -> bool {
    let Some(name) = attr.meta_item(db).and_then(|it| it.name(db)) else {
        return false;
    };
    if name != target || !RS_BUILTIN_ATTRIBUTES.contains_key(&name) {
        return false;
    }
    match attr
        .find_in_scope(db, &name, MACROS)
        .and_then(|it| it.cast::<PsiNode<RsFunction>>())
    {
        Some(proc_macro) => !proc_macro.is_attribute_proc_macro_def(db),
        None => true,
    }
}
