//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/RsMacroCallDataWithHash.kt

use rover_base::stdext::HashCode;

use crate::macros::rs_macro_call_data::RsMacroCallData;

/// A macro call together with the hash of its body. `body_hash` is `None` if the call can't be
/// hashed, in which case its expansion is not cached.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RsMacroCallDataWithHash {
    pub data: RsMacroCallData,
    pub body_hash: Option<HashCode>,
}

impl RsMacroCallDataWithHash {
    pub fn new(data: RsMacroCallData, body_hash: Option<HashCode>) -> RsMacroCallDataWithHash {
        RsMacroCallDataWithHash { data, body_hash }
    }

    /// The hash of the call body mixed with the hash of the environment the call is expanded
    /// in, which procedural macros can observe.
    pub fn hash_with_env(&self) -> Option<HashCode> {
        let body_hash = self.body_hash?;
        let mut entries: Vec<(&String, &String)> = self.data.env.iter().collect();
        entries.sort_by(|(a, _), (b, _)| a.cmp(b));
        let env = entries
            .iter()
            .map(|(key, value)| format!("{key}={value}"))
            .collect::<Vec<_>>()
            .join(";");
        Some(HashCode::mix(body_hash, HashCode::compute(&env)))
    }
}
