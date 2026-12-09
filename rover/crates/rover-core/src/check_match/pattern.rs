//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/utils/checkMatch/Pattern.kt

use rover_db::RoverDb;
use rover_syntax::literal::escape_identifier_if_needed;

use crate::check_match::check_match_utils::CheckMatchException;
use crate::check_match::constructor::Constructor;
use crate::check_match::pattern_kind::PatternKind;
use crate::presentation::type_rendering::TypeRenderingExt;
use crate::psi::element::AnyRsElement;
use crate::psi::ext::{RsElementExt, RsEnumVariantExt, RsFieldsOwner, RsNamedElement};
use crate::resolve::namespace::VALUES;
use crate::types::ty::ty::{AnyRsStructOrEnumItemElement, Ty, TyKind};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Pattern {
    pub ty: Ty,
    pub kind: PatternKind,
}

impl Pattern {
    pub fn new(ty: Ty, kind: PatternKind) -> Pattern {
        Pattern { ty, kind }
    }

    pub fn wild(ty: Ty) -> Pattern {
        Pattern::new(ty, PatternKind::Wild)
    }

    pub fn text(&self, db: &RoverDb, ctx: Option<&AnyRsElement>) -> String {
        match &self.kind {
            PatternKind::Wild => "_".to_owned(),

            PatternKind::Binding { name, .. } => name.to_string(),

            PatternKind::Variant {
                item,
                variant,
                sub_patterns,
            } => {
                let variant_name = variant.name(db).unwrap_or_default();
                let item_name = self.ty.render_insertion_safe(
                    db,
                    None,
                    usize::MAX,
                    &Default::default(),
                    false,
                    false,
                    true,
                    true,
                );

                let variant_in_scope = ctx
                    .and_then(|ctx| ctx.find_in_scope(db, &variant_name, VALUES))
                    .is_some_and(|element| {
                        matches!(
                            element,
                            AnyRsElement::EnumVariant(it) if it.parent_enum(db) == *item
                        )
                    });

                // if the variant is already in scope, it can be used as just `A` instead of full `MyEnum::A`
                let name = if variant_in_scope {
                    escape_identifier_if_needed(&variant_name).into_owned()
                } else {
                    format!(
                        "{}::{}",
                        escape_identifier_if_needed(&item_name),
                        escape_identifier_if_needed(&variant_name)
                    )
                };
                let initializer = initializer(db, variant, sub_patterns, ctx);
                format!("{name}{initializer}")
            }

            PatternKind::Leaf { sub_patterns } => match self.ty.kind() {
                TyKind::Tuple(_) => {
                    let patterns: Vec<_> = sub_patterns
                        .iter()
                        .map(|pattern| pattern.text(db, ctx))
                        .collect();
                    format!("({})", patterns.join(", "))
                }
                TyKind::Adt(adt) => match &adt.item {
                    AnyRsStructOrEnumItemElement::StructItem(item) => {
                        let name = item.name(db).unwrap_or_default();
                        let escaped_name = escape_identifier_if_needed(&name);
                        let initializer = initializer(db, item, sub_patterns, ctx);
                        format!("{escaped_name}{initializer}")
                    }
                    AnyRsStructOrEnumItemElement::EnumItem(_) => {
                        tracing::error!("leaf pattern of an enum type");
                        String::new()
                    }
                },
                _ => String::new(),
            },

            PatternKind::Range {
                lc,
                rc,
                is_inclusive,
            } => format!("{lc}{}{rc}", if *is_inclusive { ".." } else { "..=" }),

            PatternKind::Deref { sub_pattern } => format!("&{}", sub_pattern.text(db, ctx)),

            PatternKind::Const { value } => value.to_string(),

            PatternKind::Slice(_) | PatternKind::Array(_) => {
                tracing::error!("slice and array patterns are not supported");
                String::new()
            }
        }
    }

    pub fn constructors(&self) -> Result<Option<Vec<Constructor>>, CheckMatchException> {
        match &self.kind {
            PatternKind::Wild | PatternKind::Binding { .. } => Ok(None),
            PatternKind::Variant { variant, .. } => Ok(Some(vec![Constructor::Variant {
                variant: variant.clone(),
            }])),
            PatternKind::Leaf { .. } | PatternKind::Deref { .. } => {
                Ok(Some(vec![Constructor::Single]))
            }
            PatternKind::Const { value } => Ok(Some(vec![Constructor::ConstantValue {
                value: value.clone(),
            }])),
            PatternKind::Range {
                lc,
                rc,
                is_inclusive,
            } => Ok(Some(vec![Constructor::ConstantRange {
                start: lc.clone(),
                end: rc.clone(),
                include_end: *is_inclusive,
            }])),
            PatternKind::Slice(_) | PatternKind::Array(_) => Err(CheckMatchException::new(
                "Slice and array patterns are not supported",
            )),
        }
    }

    /// The type of the pattern suitable for generating constructors: the dereferenced [`Self::ty`]
    /// when it is a (multi)reference to an enum, [`Self::ty`] otherwise.
    pub fn ergonomic_type(&self) -> Ty {
        let mut referenced_base = &self.ty;
        while let TyKind::Reference(reference) = referenced_base.kind() {
            referenced_base = &reference.referenced;
        }
        match referenced_base.kind() {
            TyKind::Adt(adt) if matches!(adt.item, AnyRsStructOrEnumItemElement::EnumItem(_)) => {
                referenced_base.clone()
            }
            _ => self.ty.clone(),
        }
    }
}

fn initializer<T: RsFieldsOwner>(
    db: &RoverDb,
    owner: &T,
    sub_patterns: &[Pattern],
    ctx: Option<&AnyRsElement>,
) -> String {
    if let Some(block_fields) = owner.block_fields(db) {
        if sub_patterns
            .iter()
            .all(|pattern| matches!(pattern.kind, PatternKind::Wild))
        {
            return "{ .. }".to_owned();
        }
        let fields = block_fields.named_field_decl_list(db);
        let patterns: Vec<_> = sub_patterns
            .iter()
            .enumerate()
            .map(|(index, pattern)| {
                let name = fields
                    .get(index)
                    .and_then(|field| field.name(db))
                    .unwrap_or_default();
                format!(
                    "{}: {}",
                    escape_identifier_if_needed(&name),
                    pattern.text(db, ctx)
                )
            })
            .collect();
        format!("{{{}}}", patterns.join(","))
    } else if owner.tuple_fields(db).is_some() {
        let patterns: Vec<_> = sub_patterns
            .iter()
            .map(|pattern| pattern.text(db, ctx))
            .collect();
        format!("({})", patterns.join(","))
    } else {
        String::new()
    }
}
