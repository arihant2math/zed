//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/TyFingerprint.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsTypeReference;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use smol_str::SmolStr;

use crate::psi::element::PsiNode;
use crate::types::ty::ty::Ty;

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
        todo!()
    }

    pub fn create_ty(db: &RoverDb, type_: &Ty) -> Option<TyFingerprint> {
        todo!()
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
