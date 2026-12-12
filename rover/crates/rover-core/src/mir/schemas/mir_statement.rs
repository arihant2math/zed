//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/schemas/MirStatement.kt

use crate::mir::schemas::{MirLocal, MirPlace, MirRvalue, MirSourceInfo};
use crate::psi::element::AnyRsElement;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MirStatement {
    pub source: MirSourceInfo,
    pub kind: MirStatementKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum MirStatementKind {
    Assign {
        place: MirPlace,
        rvalue: MirRvalue,
    },
    StorageDead {
        local: MirLocal,
    },
    StorageLive {
        local: MirLocal,
    },
    FakeRead {
        cause: FakeReadCause,
        place: MirPlace,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[allow(clippy::enum_variant_names)]
pub enum FakeReadCause {
    ForMatchedPlace(Option<AnyRsElement>),
    ForLet(Option<AnyRsElement>),
    ForIndex,
}

impl MirStatement {
    pub fn new(kind: MirStatementKind, source: MirSourceInfo) -> MirStatement {
        MirStatement { source, kind }
    }
}
