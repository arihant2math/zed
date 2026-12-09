//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsFnPointerType.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsFnPointerType, RsValueParameter};
use smol_str::SmolStr;

use crate::psi::element::PsiNode;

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
        todo!()
    }

    fn is_extern(&self, db: &RoverDb) -> bool {
        todo!()
    }

    fn abi_name(&self, db: &RoverDb) -> Option<SmolStr> {
        todo!()
    }
}
