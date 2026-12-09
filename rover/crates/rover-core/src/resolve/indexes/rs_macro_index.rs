//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve/indexes/RsMacroIndex.kt

use std::sync::Arc;

use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsMacro;
use rustc_hash::FxHashMap;

use crate::psi::element::{AnyRsMod, PsiNode};

/// Exported `macro_rules!` macros, indexed by
/// [`RS_MACRO_INDEX`](crate::stubs::stub_indexing::RS_MACRO_INDEX).
pub struct RsMacroIndex;

impl RsMacroIndex {
    /// The exported macros of every crate root, without macros whose names are declared more than
    /// once (possible under `#[cfg]` attributes). Cached until the Rust structure changes.
    pub fn all_exported_macros(db: &RoverDb) -> Arc<FxHashMap<AnyRsMod, Vec<PsiNode<RsMacro>>>> {
        todo!()
    }
}
