//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsForeignModItem.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsForeignModItem;
use smol_str::SmolStr;

use crate::psi::element::PsiNode;

pub trait RsForeignModItemExt {
    /// The ABI of the block, `C` if it has none.
    fn effective_abi(&self, db: &RoverDb) -> SmolStr {
        self.abi(db).unwrap_or_else(|| SmolStr::new_static("C"))
    }

    /// The ABI string literal of the block, from the stub when available.
    fn abi(&self, db: &RoverDb) -> Option<SmolStr>;
}

impl RsForeignModItemExt for PsiNode<RsForeignModItem> {
    fn abi(&self, db: &RoverDb) -> Option<SmolStr> {
        todo!()
    }
}
