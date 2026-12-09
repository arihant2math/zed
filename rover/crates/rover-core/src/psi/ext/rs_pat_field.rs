//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsPatField.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsPat, RsPatBinding, RsPatField};
use rover_syntax::red::SyntaxToken;
use smol_str::SmolStr;

use crate::psi::element::PsiNode;

/// The shape of a field of a struct pattern: `PatField ::= identifier ':' Pat | box? PatBinding`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum RsPatFieldKind {
    Full {
        ident: SyntaxToken,
        pat: PsiNode<RsPat>,
    },
    Shorthand {
        binding: PsiNode<RsPatBinding>,
        is_box: bool,
    },
}

impl RsPatFieldKind {
    pub fn field_name(&self, db: &RoverDb) -> SmolStr {
        todo!()
    }
}

pub trait RsPatFieldExt {
    /// The shape of the field, IntelliJ-Rust's `RsPatField.kind`.
    fn pat_field_kind(&self, db: &RoverDb) -> RsPatFieldKind;
}

impl RsPatFieldExt for PsiNode<RsPatField> {
    fn pat_field_kind(&self, db: &RoverDb) -> RsPatFieldKind {
        todo!()
    }
}
