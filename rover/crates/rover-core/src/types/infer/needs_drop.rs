//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/infer/NeedsDrop.kt

use rover_syntax::generated::nodes::RsEnumItem;
use rustc_hash::FxHashMap;

use crate::psi::element::{AnyRsElement, PsiNode};
use crate::psi::ext::{AnyRsFieldsOwner, RsFieldsOwner, RsStructItemExt, RsStructKind};
use crate::resolve::{DEFAULT_RECURSION_LIMIT, ImplLookup};
use crate::resolve2::get_recursion_limit;
use crate::types::extensions::ExtensionsRsTypeReferenceExt;
use crate::types::infer::fold::FoldExt;
use crate::types::substitution::Substitution;
use crate::types::ty::{AnyRsStructOrEnumItemElement, Ty, TyAdt, TyKind, TyTuple};
use crate::utils::evaluation::ThreeValuedLogic;

pub trait NeedsDropExt {
    // TODO Param, Placeholder, Infer, Generators, Closures
    fn needs_drop(&self, ty: &Ty, rs_element: &AnyRsElement) -> ThreeValuedLogic;
}

impl NeedsDropExt for ImplLookup<'_> {
    fn needs_drop(&self, ty: &Ty, rs_element: &AnyRsElement) -> ThreeValuedLogic {
        let recursion_limit = usize::try_from(get_recursion_limit(self.db(), rs_element))
            .unwrap_or(DEFAULT_RECURSION_LIMIT);
        NeedsDropCheck::new(self, recursion_limit).needs_drop(ty, 0)
    }
}

struct NeedsDropCheck<'a, 'db> {
    impl_lookup: &'a ImplLookup<'db>,
    recursion_limit: usize,
    needs_drop_cache: FxHashMap<Ty, ThreeValuedLogic>,
}

impl<'a, 'db> NeedsDropCheck<'a, 'db> {
    fn new(impl_lookup: &'a ImplLookup<'db>, recursion_limit: usize) -> NeedsDropCheck<'a, 'db> {
        NeedsDropCheck {
            impl_lookup,
            recursion_limit,
            needs_drop_cache: FxHashMap::default(),
        }
    }

    fn needs_drop(&mut self, ty: &Ty, depth: usize) -> ThreeValuedLogic {
        if let Some(cached) = self.needs_drop_cache.get(ty) {
            return *cached;
        }
        let result = self.needs_drop_raw(ty, depth);
        self.needs_drop_cache.insert(ty.clone(), result);
        result
    }

    fn needs_drop_raw(&mut self, ty: &Ty, depth: usize) -> ThreeValuedLogic {
        if depth > self.recursion_limit {
            return ThreeValuedLogic::True;
        }

        match ty.kind() {
            TyKind::Unknown => ThreeValuedLogic::Unknown,
            TyKind::Anon(_) | TyKind::TraitObject(_) => ThreeValuedLogic::True,
            TyKind::Reference(_)
            | TyKind::Pointer(_)
            | TyKind::FunctionDef(_)
            | TyKind::FunctionPointer(_)
            | TyKind::Closure(_) => ThreeValuedLogic::False,
            _ if ty.is_primitive() => ThreeValuedLogic::False,
            _ if self.impl_lookup.is_drop(ty) == ThreeValuedLogic::True => ThreeValuedLogic::True,
            _ if self.impl_lookup.is_copy(ty) == ThreeValuedLogic::True => ThreeValuedLogic::False,
            TyKind::Adt(adt) => self.check_adt(adt, depth),
            TyKind::Tuple(tuple) => self.check_tuple(tuple, depth),
            TyKind::Array(array) => self.needs_drop(&array.base, depth + 1),
            TyKind::Slice(slice) => self.needs_drop(&slice.element_type, depth + 1),
            _ => ThreeValuedLogic::Unknown,
        }
    }

    fn check_adt(&mut self, ty: &TyAdt, depth: usize) -> ThreeValuedLogic {
        let db = self.impl_lookup.db();
        if self.impl_lookup.items().manually_drop(db).as_ref() == Some(&ty.item) {
            return ThreeValuedLogic::False;
        }

        let substitution = ty.type_parameter_values(db);
        match &ty.item {
            AnyRsStructOrEnumItemElement::StructItem(item) => {
                if item.struct_kind(db) == RsStructKind::Union {
                    return ThreeValuedLogic::False;
                }
                let owner = AnyRsFieldsOwner::StructItem(item.clone());
                self.check_adt_fields(&owner, &substitution, depth)
            }
            AnyRsStructOrEnumItemElement::EnumItem(item) => {
                self.check_enum(item, &substitution, depth)
            }
        }
    }

    fn check_tuple(&mut self, ty: &TyTuple, depth: usize) -> ThreeValuedLogic {
        let mut result = ThreeValuedLogic::False;
        for type_ in &ty.types {
            result = result.or(self.needs_drop(type_, depth + 1));
            if result == ThreeValuedLogic::True {
                return ThreeValuedLogic::True;
            }
        }
        result
    }

    fn check_enum(
        &mut self,
        enum_: &PsiNode<RsEnumItem>,
        substitution: &Substitution,
        depth: usize,
    ) -> ThreeValuedLogic {
        let db = self.impl_lookup.db();
        let Some(body) = enum_.enum_body(db) else {
            return ThreeValuedLogic::False;
        };
        let mut result = ThreeValuedLogic::False;
        for variant in body.enum_variant_list(db) {
            let owner = AnyRsFieldsOwner::EnumVariant(variant);
            result = result.or(self.check_adt_fields(&owner, substitution, depth));
            if result == ThreeValuedLogic::True {
                return ThreeValuedLogic::True;
            }
        }
        result
    }

    fn check_adt_fields(
        &mut self,
        fields_owner: &AnyRsFieldsOwner,
        substitution: &Substitution,
        depth: usize,
    ) -> ThreeValuedLogic {
        let db = self.impl_lookup.db();
        let type_references = fields_owner
            .tuple_fields(db)
            .map(|fields| {
                fields
                    .tuple_field_decl_list(db)
                    .into_iter()
                    .map(|field| field.type_reference(db))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
            .into_iter()
            .chain(
                fields_owner
                    .block_fields(db)
                    .map(|fields| {
                        fields
                            .named_field_decl_list(db)
                            .into_iter()
                            .map(|field| field.type_reference(db))
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default(),
            );

        let mut result = ThreeValuedLogic::False;
        for type_reference in type_references {
            result = result.or(match type_reference {
                Some(type_reference) => {
                    let ty = type_reference.raw_type(db).substitute(substitution);
                    self.needs_drop(&ty, depth + 1)
                }
                None => ThreeValuedLogic::Unknown,
            });
            if result == ThreeValuedLogic::True {
                return ThreeValuedLogic::True;
            }
        }
        result
    }
}
