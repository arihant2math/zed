//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/TyFingerprint.kt

use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsArrayType, RsPathType, RsRefLikeType, RsTraitType, RsTypeReference,
};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use smol_str::SmolStr;

use crate::psi::element::PsiNode;
use crate::psi::ext::{
    PsiElementPsiNodeExt, RsArrayTypeExt, RsNamedElement, RsRefLikeTypeExt, RsReferenceElementBase,
    RsTraitTypeExt, RsTypeReferenceExt,
};
use crate::types::ty::ty::{Ty, TyFloat, TyInfer, TyInteger, TyKind};

/// A type fingerprint used for indexing. It satisfies two properties:
///
/// * `ty1 == ty2 => fingerprint(ty1) == fingerprint(ty2)`;
/// * the fingerprint can be computed without name resolution.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TyFingerprint {
    pub name: SmolStr,
}

impl TyFingerprint {
    pub const TYPE_PARAMETER_OR_MACRO_FINGERPRINT: TyFingerprint = TyFingerprint {
        name: SmolStr::new_static("#T"),
    };
    const ANY_INTEGER_FINGERPRINT: TyFingerprint = TyFingerprint {
        name: SmolStr::new_static("{integer}"),
    };
    const ANY_FLOAT_FINGERPRINT: TyFingerprint = TyFingerprint {
        name: SmolStr::new_static("{float}"),
    };

    pub fn new(name: impl Into<SmolStr>) -> TyFingerprint {
        TyFingerprint { name: name.into() }
    }

    /// The fingerprints of a type reference, where `type_parameters` are the names of the type
    /// parameters in scope. Keep in sync with the lowering of type references.
    pub fn create_rs_type_reference(
        db: &RoverDb,
        ref_: &PsiNode<RsTypeReference>,
        type_parameters: &[SmolStr],
    ) -> Vec<TyFingerprint> {
        let type_ = ref_.skip_parens(db);
        let fingerprint = match SyntaxKind::from_raw(type_.raw_kind()) {
            Some(SyntaxKind::TUPLE_TYPE) => TyFingerprint::new("(tuple)"),
            Some(SyntaxKind::UNIT_TYPE) => TyFingerprint::new("()"),
            Some(SyntaxKind::NEVER_TYPE) => TyFingerprint::new("!"),
            Some(SyntaxKind::INFER_TYPE) => return Vec::new(),
            Some(SyntaxKind::PATH_TYPE) => {
                let Some(name) = type_
                    .cast::<RsPathType>()
                    .and_then(|it| it.path(db))
                    .and_then(|it| it.reference_name(db))
                else {
                    return Vec::new();
                };
                if type_parameters.contains(&name) {
                    TyFingerprint::TYPE_PARAMETER_OR_MACRO_FINGERPRINT
                } else if TyInteger::NAMES.contains(&name.as_str()) {
                    return vec![
                        TyFingerprint::new(name),
                        TyFingerprint::ANY_INTEGER_FINGERPRINT,
                    ];
                } else if TyFloat::NAMES.contains(&name.as_str()) {
                    return vec![
                        TyFingerprint::new(name),
                        TyFingerprint::ANY_FLOAT_FINGERPRINT,
                    ];
                } else {
                    TyFingerprint::new(name)
                }
            }
            Some(SyntaxKind::REF_LIKE_TYPE) => {
                let Some(ref_like) = type_.cast::<RsRefLikeType>() else {
                    return Vec::new();
                };
                if ref_like.is_pointer(db) {
                    TyFingerprint::new("*T")
                } else {
                    return ref_like
                        .type_reference(db)
                        .map(|it| TyFingerprint::create_rs_type_reference(db, &it, type_parameters))
                        .unwrap_or_default();
                }
            }
            Some(SyntaxKind::ARRAY_TYPE) => {
                let Some(array) = type_.cast::<RsArrayType>() else {
                    return Vec::new();
                };
                if array.is_slice(db) {
                    TyFingerprint::new("[T]")
                } else {
                    TyFingerprint::new("[T;]")
                }
            }
            Some(SyntaxKind::FN_POINTER_TYPE) => TyFingerprint::new("fn()"),
            Some(SyntaxKind::TRAIT_TYPE) => match type_.cast::<RsTraitType>() {
                Some(trait_type) if !trait_type.is_impl(db) => TyFingerprint::new("dyn T"),
                _ => return Vec::new(),
            },
            Some(SyntaxKind::MACRO_TYPE) => TyFingerprint::TYPE_PARAMETER_OR_MACRO_FINGERPRINT,
            _ => return Vec::new(),
        };
        vec![fingerprint]
    }

    pub fn create_ty(db: &RoverDb, type_: &Ty) -> Option<TyFingerprint> {
        match type_.kind() {
            TyKind::Adt(adt) => adt.item.name(db).map(TyFingerprint::new),
            TyKind::Slice(_) => Some(TyFingerprint::new("[T]")),
            TyKind::Array(_) => Some(TyFingerprint::new("[T;]")),
            TyKind::Pointer(_) => Some(TyFingerprint::new("*T")),
            TyKind::Reference(reference) => TyFingerprint::create_ty(db, &reference.referenced),
            TyKind::Tuple(_) => Some(TyFingerprint::new("(tuple)")),
            TyKind::Unit(_) => Some(TyFingerprint::new("()")),
            TyKind::Never => Some(TyFingerprint::new("!")),
            TyKind::Bool(_) => Some(TyFingerprint::new("bool")),
            TyKind::Char(_) => Some(TyFingerprint::new("char")),
            TyKind::Str(_) => Some(TyFingerprint::new("str")),
            TyKind::Integer(integer, _) => Some(TyFingerprint::new(integer.name())),
            TyKind::Float(float, _) => Some(TyFingerprint::new(float.name())),
            TyKind::FunctionDef(_) | TyKind::FunctionPointer(_) | TyKind::Closure(_) => {
                Some(TyFingerprint::new("fn()"))
            }
            TyKind::TraitObject(_) => Some(TyFingerprint::new("dyn T")),
            TyKind::Infer(TyInfer::IntVar(_)) => Some(TyFingerprint::ANY_INTEGER_FINGERPRINT),
            TyKind::Infer(TyInfer::FloatVar(_)) => Some(TyFingerprint::ANY_FLOAT_FINGERPRINT),
            _ => None,
        }
    }
}

impl Serialize for TyFingerprint {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.name)
    }
}

impl<'de> Deserialize<'de> for TyFingerprint {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<TyFingerprint, D::Error> {
        String::deserialize(deserializer).map(TyFingerprint::new)
    }
}
