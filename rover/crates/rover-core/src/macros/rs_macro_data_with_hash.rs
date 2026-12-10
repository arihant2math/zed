//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/RsMacroDataWithHash.kt

use std::sync::Arc;

use rover_base::stdext::HashCode;
use rover_db::RoverDb;

use crate::macros::errors::ResolveMacroWithoutPsiError;
use crate::macros::rs_macro_call_data_with_hash::RsMacroCallDataWithHash;
use crate::macros::rs_macro_data::{
    MacroDefinitionData, RsBuiltinMacroData, RsDeclMacroData, RsMacroData, RsProcMacroData,
};
use crate::psi::element::AnyRsNamedElement;
use crate::psi::ext::{
    AnyRsMacroDefinitionBase, RsElementExt, RsFunctionExt, RsMacroDefinitionBase, RsNamedElement,
};
use crate::resolve2::MacroDefInfo;

/// A macro definition together with the hash of its body. `body_hash` is `None` if the
/// definition can't be hashed, in which case its expansions are not cached.
#[derive(Debug, Clone)]
pub struct RsMacroDataWithHash<T> {
    pub data: T,
    pub body_hash: Option<HashCode>,
}

impl<T> RsMacroDataWithHash<T> {
    pub fn new(data: T, body_hash: Option<HashCode>) -> RsMacroDataWithHash<T> {
        RsMacroDataWithHash { data, body_hash }
    }

    /// The hash identifying the expansion of `call` by this macro: the key of the expansion in
    /// the macro expansion cache.
    pub fn mix_hash(&self, call: &RsMacroCallDataWithHash) -> Option<HashCode>
    where
        T: MacroDefinitionData,
    {
        let call_hash = if self.data.is_proc_macro() {
            call.hash_with_env()
        } else {
            call.body_hash
        };
        Some(HashCode::mix(self.body_hash?, call_hash?))
    }

    pub fn into_macro_data(self) -> RsMacroDataWithHash<RsMacroData>
    where
        T: Into<RsMacroData>,
    {
        RsMacroDataWithHash::new(self.data.into(), self.body_hash)
    }
}

impl RsMacroDataWithHash<RsMacroData> {
    /// The data of the macro defined by `def`: a `macro_rules!`/`macro` definition or a
    /// procedural macro function. `None` if `def` is neither or can't be expanded.
    pub fn from_psi(
        db: &RoverDb,
        def: &AnyRsNamedElement,
    ) -> Option<RsMacroDataWithHash<RsMacroData>> {
        match def {
            AnyRsNamedElement::Macro(_) | AnyRsNamedElement::Macro2(_) => {
                let def: AnyRsMacroDefinitionBase = def.cast()?;
                if def.has_rustc_builtin_macro(db) {
                    Some(
                        RsBuiltinMacroData::new(def.name(db)?)
                            .with_hash()
                            .into_macro_data(),
                    )
                } else {
                    let data = RsDeclMacroData::from_def(db, &def);
                    let body_hash = def
                        .body_hash(db)
                        .map(|hash| RsDeclMacroData::mix_edition_hash(hash, data.edition));
                    Some(RsMacroDataWithHash::new(data.into(), body_hash))
                }
            }
            AnyRsNamedElement::Function(function) if function.is_proc_macro_def(db) => {
                let name = function.proc_macro_name(db)?;
                let artifact = function.containing_crate(db).proc_macro_artifact()?;
                let hash = HashCode::mix(artifact.hash, HashCode::compute(&name));
                Some(RsMacroDataWithHash::new(
                    RsProcMacroData { name, artifact }.into(),
                    Some(hash),
                ))
            }
            _ => None,
        }
    }

    /// The data of the macro defined by `def` in a `DefMap`. If `error_if_identity` is set,
    /// hardcoded identity attribute proc macros are reported as
    /// [`ResolveMacroWithoutPsiError::HardcodedProcMacroAttribute`].
    pub fn from_def_info(
        def: &MacroDefInfo,
        error_if_identity: bool,
    ) -> Result<RsMacroDataWithHash<RsMacroData>, ResolveMacroWithoutPsiError> {
        match def {
            MacroDefInfo::Decl(def) => {
                if def.has_rustc_builtin_macro {
                    Ok(RsBuiltinMacroData::new(def.path.name().clone())
                        .with_hash()
                        .into_macro_data())
                } else {
                    let def = Arc::clone(def);
                    let edition = def.edition;
                    let body_hash = RsDeclMacroData::mix_edition_hash(def.body_hash, edition);
                    Ok(RsMacroDataWithHash::new(
                        RsDeclMacroData::new(move || def.body(), edition).into(),
                        Some(body_hash),
                    ))
                }
            }
            MacroDefInfo::Decl2(def) => {
                if def.has_rustc_builtin_macro {
                    Ok(RsBuiltinMacroData::new(def.path.name().clone())
                        .with_hash()
                        .into_macro_data())
                } else {
                    let def = Arc::clone(def);
                    let edition = def.edition;
                    let body_hash = RsDeclMacroData::mix_edition_hash(def.body_hash, edition);
                    Ok(RsMacroDataWithHash::new(
                        RsDeclMacroData::new(move || def.body(), edition).into(),
                        Some(body_hash),
                    ))
                }
            }
            MacroDefInfo::Proc(def) => {
                let name = def.path.name().clone();
                let artifact = def
                    .proc_macro_artifact
                    .clone()
                    .ok_or(ResolveMacroWithoutPsiError::NoProcMacroArtifact)?;
                if error_if_identity && def.kind.treat_as_builtin_attr() {
                    return Err(ResolveMacroWithoutPsiError::HardcodedProcMacroAttribute);
                }
                let hash = HashCode::mix(artifact.hash, HashCode::compute(&name));
                Ok(RsMacroDataWithHash::new(
                    RsProcMacroData { name, artifact }.into(),
                    Some(hash),
                ))
            }
        }
    }
}
