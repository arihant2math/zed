//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/RsCallable.kt

use std::sync::Arc;

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsMetaItem, RsSelfParameter};
use smol_str::SmolStr;

use crate::psi::element::PsiNode;
use crate::psi::ext::*;
use crate::resolve::known_items::*;
use crate::types::extensions::ExtensionsRsTypeReferenceExt;
use crate::types::ty::ty::Ty;

pub use crate::types::ty::ty::RsCallable;

impl RsCallable {
    pub fn name(&self, db: &RoverDb) -> Option<SmolStr> {
        match self {
            RsCallable::Function(fn_) => fn_.name(db),
            RsCallable::EnumVariant(enum_variant) => enum_variant.name(db),
            RsCallable::StructItem(struct_item) => struct_item.name(db),
        }
    }

    pub fn self_parameter(&self, db: &RoverDb) -> Option<PsiNode<RsSelfParameter>> {
        match self {
            RsCallable::Function(fn_) => fn_.self_parameter(db),
            RsCallable::EnumVariant(_) | RsCallable::StructItem(_) => None,
        }
    }

    pub fn parameter_types(&self, db: &RoverDb) -> Vec<Ty> {
        match self {
            RsCallable::Function(fn_) => fn_
                .value_parameters(db)
                .into_iter()
                .map(|it| {
                    it.type_reference(db)
                        .map_or_else(Ty::unknown, |it| it.raw_type(db))
                })
                .collect(),
            RsCallable::EnumVariant(enum_variant) => enum_variant.field_types(db),
            RsCallable::StructItem(struct_item) => struct_item.field_types(db),
        }
    }

    pub fn raw_return_type(&self, db: &RoverDb) -> Ty {
        match self {
            RsCallable::Function(fn_) => fn_.raw_return_type(db),
            RsCallable::EnumVariant(enum_variant) => enum_variant.parent_enum(db).declared_type(db),
            RsCallable::StructItem(struct_item) => struct_item.declared_type(db),
        }
    }

    pub fn is_async(&self, db: &RoverDb) -> bool {
        match self {
            RsCallable::Function(fn_) => fn_.is_async(db),
            RsCallable::EnumVariant(_) | RsCallable::StructItem(_) => false,
        }
    }

    pub fn known_items(&self, db: &RoverDb) -> Arc<KnownItems> {
        match self {
            RsCallable::Function(fn_) => fn_.known_items(db),
            RsCallable::EnumVariant(enum_variant) => enum_variant.known_items(db),
            RsCallable::StructItem(struct_item) => struct_item.known_items(db),
        }
    }

    pub fn is_actually_unsafe(&self, db: &RoverDb) -> bool {
        match self {
            RsCallable::Function(fn_) => fn_.is_actually_unsafe(db),
            RsCallable::EnumVariant(_) | RsCallable::StructItem(_) => false,
        }
    }

    pub fn owner(&self, db: &RoverDb) -> RsAbstractableOwner {
        match self {
            RsCallable::Function(fn_) => fn_.owner(db),
            RsCallable::EnumVariant(_) | RsCallable::StructItem(_) => RsAbstractableOwner::Free,
        }
    }

    pub fn is_variadic(&self, db: &RoverDb) -> bool {
        match self {
            RsCallable::Function(fn_) => fn_.is_variadic(db),
            RsCallable::EnumVariant(_) | RsCallable::StructItem(_) => false,
        }
    }

    pub fn is_intrinsic(&self, db: &RoverDb) -> bool {
        match self {
            RsCallable::Function(fn_) => fn_.is_intrinsic(db),
            RsCallable::EnumVariant(_) | RsCallable::StructItem(_) => false,
        }
    }

    pub fn query_attributes(&self, db: &RoverDb) -> QueryAttributes<PsiNode<RsMetaItem>> {
        match self {
            RsCallable::Function(fn_) => fn_.query_attributes(db),
            RsCallable::EnumVariant(enum_variant) => enum_variant.query_attributes(db),
            RsCallable::StructItem(struct_item) => struct_item.query_attributes(db),
        }
    }
}
