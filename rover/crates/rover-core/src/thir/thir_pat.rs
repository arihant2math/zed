//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/thir/ThirPat.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsEnumItem, RsExpr, RsPat, RsPatBinding, RsSelfParameter};
use smol_str::SmolStr;

use crate::mir::schemas::MirSpan;
use crate::mir::utils::{RsBindingModeWrapper, UtilsPsiElementExt};
use crate::psi::element::{AnyRsElement, PsiNode};
use crate::psi::ext::{
    RsBlockExt, RsEnumVariantExt, RsFieldDeclExt, RsFieldsOwnerExt, RsNamedElement,
    RsReferenceElement,
};
use crate::thir::{
    LocalVar, MirFieldIndex, MirVariantIndex, MirrorRsEnumItemExt, MirrorRsFieldsOwnerExt,
    ThirBindingMode, ThirError,
};
use crate::types::extensions::{
    ExtensionsRsPatBindingExt, ExtensionsRsPatExt, ExtensionsRsPatFieldExt,
};
use crate::types::infer::TypeInferenceWalkerRsSelfParameterExt;
use crate::types::ty::{AnyRsStructOrEnumItemElement, Mutability, Ty, TyKind};

// https://github.com/rust-lang/rust/blob/f7b831ac8a897273f78b9f47165cf8e54066ce4b/compiler/rustc_middle/src/thir.rs#L585
/// See also [`crate::check_match::PatternKind`].
#[derive(Debug, Clone)]
pub struct ThirPat {
    pub ty: Ty,
    pub source: MirSpan,
    pub kind: ThirPatKind,
}

#[derive(Debug, Clone)]
pub enum ThirPatKind {
    Wild,
    AscribeUserType,
    Binding {
        mutability: Mutability,
        name: SmolStr,
        mode: ThirBindingMode,
        variable: LocalVar,
        var_ty: Ty,
        subpattern: Option<Box<ThirPat>>,
        is_primary: bool,
    },
    Variant {
        item: PsiNode<RsEnumItem>,
        variant_index: MirVariantIndex,
        subpatterns: Vec<ThirFieldPat>,
    },
    /// `(...)`, `Foo(...)`, `Foo{...}`, or `Foo`, where `Foo` is a variant name from an ADT with
    /// a single variant.
    Leaf {
        subpatterns: Vec<ThirFieldPat>,
    },
    Deref {
        subpattern: Box<ThirPat>,
    },
    Const,
    Range,
    Slice,
    Array,
    Or,
}

impl ThirPat {
    pub fn new(kind: ThirPatKind, ty: Ty, source: MirSpan) -> ThirPat {
        ThirPat { ty, source, kind }
    }

    // https://github.com/rust-lang/rust/blob/f7b831ac8a897273f78b9f47165cf8e54066ce4b/compiler/rustc_mir_build/src/thir/pattern/mod.rs#L211
    /// See also `pat_kind` in [`crate::check_match::check_match_utils`].
    pub fn from_rs_pat(db: &RoverDb, pattern: &PsiNode<RsPat>) -> Result<ThirPat, ThirError> {
        let ty = pattern.type_(db);
        let span = pattern.as_span();
        match pattern.syntax_node(db) {
            RsPat::PatWild(_) => Ok(ThirPat::new(ThirPatKind::Wild, ty, span)),

            RsPat::PatIdent(pat_ident) => {
                if pat_ident.pat().is_some() {
                    return Err(unsupported("Support `x @ pat`"));
                }
                let binding = pat_ident
                    .pat_binding()
                    .map(PsiNode::new)
                    .ok_or_else(|| malformed("Invalid RsPatIdent"))?;
                let resolved = binding
                    .reference(db)
                    .and_then(|reference| reference.resolve(db));
                match resolved {
                    Some(AnyRsElement::EnumVariant(variant)) => {
                        if !matches!(ty.kind(), TyKind::Adt(_)) {
                            return Err(malformed(
                                "Expected TyAdt for RsPatIdent resolved to RsEnumVariant",
                            ));
                        }
                        ThirPat::lower_variant_or_leaf(
                            db,
                            &AnyRsElement::EnumVariant(variant),
                            span,
                            ty,
                            Vec::new(),
                        )
                    }
                    Some(AnyRsElement::Constant(_)) => {
                        Err(unsupported("constant in identifier pattern"))
                    }
                    _ => ThirPat::lower_pat_ident(db, &binding, ty, span),
                }
            }

            RsPat::PatConst(pat_const) => {
                let TyKind::Adt(adt) = ty.kind() else {
                    return Err(unsupported("constant pattern of a non-ADT type"));
                };
                let AnyRsStructOrEnumItemElement::EnumItem(item) = &adt.item else {
                    return Err(malformed("Unresolved constant"));
                };
                let expr = match pat_const.expr() {
                    Some(RsExpr::BlockExpr(block_expr)) if block_expr.const_().is_some() => {
                        PsiNode::new(block_expr)
                            .block(db)
                            .and_then(|block| block.expanded_tail_expr(db))
                            .map(|tail| tail.syntax_node(db))
                    }
                    expr => expr,
                };
                let path = match expr {
                    Some(RsExpr::PathExpr(path_expr)) => PsiNode::new(path_expr).path(db),
                    _ => return Err(malformed("Constant pattern is not a path expression")),
                };
                let path = path.ok_or_else(|| malformed("Path expression without a path"))?;
                let variant = path
                    .reference(db)
                    .and_then(|reference| reference.resolve(db))
                    .and_then(|resolved| match resolved {
                        AnyRsElement::EnumVariant(variant) => Some(variant),
                        _ => None,
                    })
                    .ok_or_else(|| malformed(format!("Can't resolve {}", path.text(db))))?;
                let variant_index = item
                    .index_of_variant(db, &variant)
                    .ok_or_else(|| malformed("Can't find enum variant"))?;
                let kind = ThirPatKind::Variant {
                    item: item.clone(),
                    variant_index,
                    subpatterns: Vec::new(),
                };
                Ok(ThirPat::new(kind, ty, span))
            }

            RsPat::PatRange(_) => Err(unsupported("range pattern")),

            RsPat::PatRef(pat_ref) => {
                let sub = pat_ref
                    .pat()
                    .ok_or_else(|| malformed("Incomplete reference pattern"))?;
                let subpattern = Box::new(ThirPat::from_rs_pat(db, &PsiNode::new(sub))?);
                Ok(ThirPat::new(ThirPatKind::Deref { subpattern }, ty, span))
            }

            RsPat::PatSlice(_) => Err(unsupported("slice pattern")),

            RsPat::PatTup(pat_tup) => {
                let TyKind::Tuple(tuple) = ty.kind() else {
                    return Err(malformed("Unexpected type for tuple pattern"));
                };
                let pats: Vec<_> = pat_tup.pat_list().map(PsiNode::new).collect();
                let subpatterns = ThirPat::lower_tuple_subpats(db, &pats, tuple.types.len())?;
                Ok(ThirPat::new(ThirPatKind::Leaf { subpatterns }, ty, span))
            }

            RsPat::PatTupleStruct(pat_tuple_struct) => {
                if !matches!(ty.kind(), TyKind::Adt(_)) {
                    return Err(malformed("Tuple struct pattern not applied to an ADT"));
                }
                let path = pat_tuple_struct
                    .path()
                    .map(PsiNode::new)
                    .ok_or_else(|| malformed("Unresolved variant"))?;
                let Some(AnyRsElement::EnumVariant(variant)) = path
                    .reference(db)
                    .and_then(|reference| reference.resolve(db))
                else {
                    return Err(malformed("Unresolved variant"));
                };
                let pats: Vec<_> = pat_tuple_struct.pat_list().map(PsiNode::new).collect();
                let subpatterns =
                    ThirPat::lower_tuple_subpats(db, &pats, variant.positional_fields(db).len())?;
                ThirPat::lower_variant_or_leaf(
                    db,
                    &AnyRsElement::EnumVariant(variant),
                    span,
                    ty,
                    subpatterns,
                )
            }

            RsPat::PatStruct(pat_struct) => {
                if !matches!(ty.kind(), TyKind::Adt(_)) {
                    return Err(malformed("Struct pattern not applied to an ADT"));
                }
                let path = pat_struct
                    .path()
                    .map(PsiNode::new)
                    .ok_or_else(|| malformed("Unresolved path for pat struct"))?;
                let item = path
                    .reference(db)
                    .and_then(|reference| reference.resolve(db))
                    .filter(|resolved| {
                        matches!(
                            resolved,
                            AnyRsElement::StructItem(_) | AnyRsElement::EnumVariant(_)
                        )
                    })
                    .ok_or_else(|| malformed("Unresolved path for pat struct"))?;

                let mut subpatterns = Vec::new();
                for pat_field in pat_struct.pat_field_list() {
                    let (resolved, pattern) = if let Some(full) = pat_field.pat_field_full() {
                        let pat = full
                            .pat()
                            .ok_or_else(|| malformed("Incomplete pattern field"))?;
                        let pattern = ThirPat::from_rs_pat(db, &PsiNode::new(pat))?;
                        let resolved = PsiNode::new(full)
                            .reference(db)
                            .and_then(|reference| reference.resolve(db));
                        (resolved, pattern)
                    } else if let Some(binding) = pat_field.pat_binding() {
                        let binding = PsiNode::new(binding);
                        let pat_field = PsiNode::new(pat_field);
                        let field_ty = ExtensionsRsPatFieldExt::type_(&pat_field, db);
                        let pattern =
                            ThirPat::lower_pat_ident(db, &binding, field_ty, pat_field.as_span())?;
                        let resolved = binding
                            .reference(db)
                            .and_then(|reference| reference.resolve(db));
                        (resolved, pattern)
                    } else {
                        return Err(malformed("Invalid RsPatField"));
                    };
                    let field = field_index(db, resolved)?;
                    subpatterns.push(ThirFieldPat { field, pattern });
                }
                ThirPat::lower_variant_or_leaf(db, &item, span, ty, subpatterns)
            }

            RsPat::OrPat(_) => Err(unsupported("or pattern")),

            RsPat::PatMacro(_) => Err(unsupported("pattern macro")),

            other => Err(unsupported(format!(
                "Not implemented for pattern {}",
                PsiNode::new(other).text(db)
            ))),
        }
    }

    pub fn from_rs_self_parameter(db: &RoverDb, self_: &PsiNode<RsSelfParameter>) -> ThirPat {
        let node = self_.syntax_node(db);
        let ty = self_.type_of_value(db);
        let kind = ThirPatKind::Binding {
            mutability: Mutability::value_of(node.mut_().is_some() && node.and().is_none()),
            name: SmolStr::new_static("self"),
            mode: ThirBindingMode::ByValue,
            variable: LocalVar::from(self_.clone()),
            var_ty: ty.clone(),
            subpattern: None,
            is_primary: true,
        };
        ThirPat::new(kind, ty, self_.as_span())
    }

    fn lower_pat_ident(
        db: &RoverDb,
        binding: &PsiNode<RsPatBinding>,
        ty: Ty,
        span: MirSpan,
    ) -> Result<ThirPat, ThirError> {
        let binding_mode =
            RsBindingModeWrapper::new(binding.syntax_node(db).binding_mode().map(PsiNode::new));
        if binding_mode.ref_(db).is_some() {
            return Err(unsupported("by-reference binding"));
        }
        let kind = ThirPatKind::Binding {
            mutability: binding_mode.mutability(db),
            name: binding
                .name(db)
                .ok_or_else(|| malformed("Could not get name of pattern binding"))?,
            mode: ThirBindingMode::ByValue,
            variable: LocalVar::from(binding.clone()),
            var_ty: ty.clone(),
            subpattern: None,
            is_primary: true,
        };
        Ok(ThirPat::new(kind, ty, span))
    }

    fn lower_tuple_subpats(
        db: &RoverDb,
        pats: &[PsiNode<RsPat>],
        expected_len: usize,
    ) -> Result<Vec<ThirFieldPat>, ThirError> {
        let is_rest = |pat: &PsiNode<RsPat>| matches!(pat.syntax_node(db), RsPat::PatRest(_));
        if pats.iter().filter(|pat| is_rest(pat)).count() > 1 {
            return Err(malformed("More then one .. in tuple pattern"));
        }
        let mut has_pat_rest = false;
        let mut subpatterns = Vec::new();
        for (i, pat) in pats.iter().enumerate() {
            if is_rest(pat) {
                has_pat_rest = true;
                continue;
            }
            let field = if has_pat_rest {
                (i + expected_len)
                    .checked_sub(pats.len())
                    .ok_or_else(|| malformed("Too many subpatterns in tuple pattern"))?
            } else {
                i
            };
            subpatterns.push(ThirFieldPat {
                field,
                pattern: ThirPat::from_rs_pat(db, pat)?,
            });
        }
        Ok(subpatterns)
    }

    fn lower_variant_or_leaf(
        db: &RoverDb,
        item: &AnyRsElement,
        span: MirSpan,
        ty: Ty,
        subpatterns: Vec<ThirFieldPat>,
    ) -> Result<ThirPat, ThirError> {
        match item {
            AnyRsElement::EnumVariant(variant) => {
                let enum_ = variant.parent_enum(db);
                let variant_index = enum_
                    .index_of_variant(db, variant)
                    .ok_or_else(|| malformed("Can't find enum variant"))?;
                let kind = ThirPatKind::Variant {
                    item: enum_,
                    variant_index,
                    subpatterns,
                };
                Ok(ThirPat::new(kind, ty, span))
            }
            AnyRsElement::StructItem(_) => {
                Ok(ThirPat::new(ThirPatKind::Leaf { subpatterns }, ty, span))
            }
            _ => Err(malformed(format!("Impossible case {item:?}"))),
        }
    }
}

fn unsupported(message: impl Into<String>) -> ThirError {
    ThirError::Unsupported(message.into())
}

fn malformed(message: impl Into<String>) -> ThirError {
    ThirError::Malformed(message.into())
}

/// The index of the field a struct pattern field resolved to within its owner.
fn field_index(db: &RoverDb, resolved: Option<AnyRsElement>) -> Result<MirFieldIndex, ThirError> {
    let index = match resolved {
        Some(AnyRsElement::NamedFieldDecl(field)) => field
            .owner(db)
            .and_then(|owner| owner.index_of_field(db, &field)),
        Some(AnyRsElement::TupleFieldDecl(field)) => field
            .owner(db)
            .and_then(|owner| owner.index_of_field(db, &field)),
        _ => return Err(malformed("Unexpected resolve result")),
    };
    index.ok_or_else(|| malformed("Can't find field"))
}

#[derive(Debug, Clone)]
pub struct ThirFieldPat {
    pub field: MirFieldIndex,
    pub pattern: ThirPat,
}

pub trait ThirPatExt {
    fn simple_ident(&self) -> Option<SmolStr>;
}

impl ThirPatExt for ThirPat {
    fn simple_ident(&self) -> Option<SmolStr> {
        match &self.kind {
            ThirPatKind::Binding {
                name,
                mode: ThirBindingMode::ByValue,
                subpattern: None,
                ..
            } => Some(name.clone()),
            _ => None,
        }
    }
}
