//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsFnPointerType.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsFnPointerType, RsValueParameter};
use smol_str::SmolStr;

use crate::psi::element::PsiNode;
use crate::psi::ext::{PsiElementPsiNodeExt, RsLitExprExt};

pub trait RsFnPointerTypeExt {
    fn value_parameters(&self, db: &RoverDb) -> Vec<PsiNode<RsValueParameter>>;

    fn is_unsafe(&self, db: &RoverDb) -> bool;

    fn is_extern(&self, db: &RoverDb) -> bool;

    /// The ABI string literal.
    fn abi_name(&self, db: &RoverDb) -> Option<SmolStr>;
}

impl RsFnPointerTypeExt for PsiNode<RsFnPointerType> {
    fn value_parameters(&self, db: &RoverDb) -> Vec<PsiNode<RsValueParameter>> {
        self.value_parameter_list(db)
            .map(|list| list.value_parameter_list(db))
            .unwrap_or_default()
    }

    fn is_unsafe(&self, db: &RoverDb) -> bool {
        match self.green_stub(db) {
            Some(stub) => stub.is_unsafe,
            None => self.syntax_node(db).unsafe_().is_some(),
        }
    }

    fn is_extern(&self, db: &RoverDb) -> bool {
        match self.green_stub(db) {
            Some(stub) => stub.is_extern,
            None => self.syntax_node(db).extern_abi().is_some(),
        }
    }

    fn abi_name(&self, db: &RoverDb) -> Option<SmolStr> {
        if let Some(name) = self.green_stub(db).and_then(|stub| stub.abi_name.clone()) {
            return Some(name);
        }
        let lit = self.syntax_node(db).extern_abi()?.lit_expr()?;
        PsiNode::new(lit).string_value(db).map(SmolStr::from)
    }
}
