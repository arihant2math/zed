//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/schemas/MirVarDebugInfo.kt

use smol_str::SmolStr;

use crate::mir::schemas::{MirConstant, MirPlace, MirSourceInfo, PlaceElem};
use crate::types::ty::Ty;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MirVarDebugInfo {
    pub name: SmolStr,
    pub source: MirSourceInfo,
    pub contents: Contents,
    /// When present, indicates what argument number this variable is in the function that it
    /// originated from (starting from 1).
    pub argument_index: Option<usize>,
}

impl MirVarDebugInfo {
    pub fn new(
        name: SmolStr,
        source: MirSourceInfo,
        contents: Contents,
        argument_index: Option<usize>,
    ) -> MirVarDebugInfo {
        MirVarDebugInfo {
            name,
            source,
            contents,
            argument_index,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Contents {
    Place(MirPlace),
    Constant(MirConstant),
    Composite { ty: Ty, fragments: Vec<Fragment> },
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Fragment {
    pub projection: Vec<PlaceElem>,
    pub contents: MirPlace,
}
