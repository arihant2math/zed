//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsForeignModItem.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsForeignModItem;
use smol_str::SmolStr;

use crate::psi::element::PsiNode;
use crate::psi::ext::{PsiElementPsiNodeExt, RsLitExprExt};

pub trait RsForeignModItemExt {
    /// The ABI of the block, `C` if it has none.
    fn effective_abi(&self, db: &RoverDb) -> SmolStr {
        self.abi(db).unwrap_or_else(|| SmolStr::new_static("C"))
    }

    /// The ABI string literal of the block, from the stub when available.
    fn abi(&self, db: &RoverDb) -> Option<SmolStr>;

    /// Whether the block is an `unsafe extern` block, whose items may be declared `safe`.
    fn is_unsafe(&self, db: &RoverDb) -> bool;
}

impl RsForeignModItemExt for PsiNode<RsForeignModItem> {
    fn abi(&self, db: &RoverDb) -> Option<SmolStr> {
        if let Some(stub) = self.green_stub(db) {
            return stub.abi.clone();
        }
        let lit = self.syntax_node(db).extern_abi()?.lit_expr()?;
        PsiNode::new(lit).string_value(db).map(SmolStr::from)
    }

    fn is_unsafe(&self, db: &RoverDb) -> bool {
        match self.green_stub(db) {
            Some(stub) => stub.is_unsafe(),
            None => self.syntax_node(db).unsafe_().is_some(),
        }
    }
}
