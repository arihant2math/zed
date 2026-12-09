//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/building/Drop.kt

use std::fmt;

use crate::mir::schemas::{MirLocal, MirSourceInfo};

#[derive(Debug, Clone)]
pub struct Drop {
    pub local: MirLocal,
    pub kind: DropKind,
    pub source: MirSourceInfo,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DropKind {
    Value,
    Storage,
}

impl Drop {
    pub fn new(local: MirLocal, kind: DropKind, source: MirSourceInfo) -> Drop {
        Drop {
            local,
            kind,
            source,
        }
    }

    pub fn fake() -> Drop {
        Drop {
            local: MirLocal::fake(),
            kind: DropKind::Storage,
            source: MirSourceInfo::fake(),
        }
    }
}

impl fmt::Display for Drop {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Drop(local={}, kind={}, source={:?})",
            self.local, self.kind, self.source
        )
    }
}

impl fmt::Display for DropKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            DropKind::Value => "VALUE",
            DropKind::Storage => "STORAGE",
        })
    }
}
