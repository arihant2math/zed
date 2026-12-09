//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/RsMacroDataWithHash.kt

use rover_base::stdext::HashCode;
use rover_db::RoverDb;

use crate::macros::errors::ResolveMacroWithoutPsiError;
use crate::macros::rs_macro_call_data_with_hash::RsMacroCallDataWithHash;
use crate::macros::rs_macro_data::{MacroDefinitionData, RsMacroData};
use crate::psi::element::AnyRsNamedElement;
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
        todo!()
    }

    /// The data of the macro defined by `def` in a `DefMap`. If `error_if_identity` is set,
    /// hardcoded identity attribute proc macros are reported as
    /// [`ResolveMacroWithoutPsiError::HardcodedProcMacroAttribute`].
    pub fn from_def_info(
        def: &MacroDefInfo,
        error_if_identity: bool,
    ) -> Result<RsMacroDataWithHash<RsMacroData>, ResolveMacroWithoutPsiError> {
        todo!()
    }
}
