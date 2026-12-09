//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/stubs/index/RsGotoClassIndex.kt

use rover_db::index::StubIndex;
use smol_str::SmolStr;

use crate::psi::element::RsNode;
use crate::stubs::stub_indexing::RS_GOTO_CLASS_INDEX;

/// Structs, enums, traits, trait aliases and type aliases outside of impls by name.
pub struct RsGotoClassIndex;

impl RsGotoClassIndex {
    pub const KEY: StubIndex<SmolStr, RsNode> = RS_GOTO_CLASS_INDEX;
}
