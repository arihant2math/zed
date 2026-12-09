//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/schemas/MirProjectionElem.kt

use smol_str::SmolStr;

use crate::mir::schemas::MirLocal;
use crate::thir::MirVariantIndex;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum MirProjectionElem<T> {
    Deref,
    Field {
        field_index: usize,
        elem: T,
    },
    Index(MirLocal),
    ConstantIndex {
        offset: i64,
        min_length: i64,
        from_end: bool,
    },
    /// "Downcast" to a variant of an enum or a generator.
    /// `name` is the name of the variant, used for printing MIR.
    Downcast {
        name: Option<SmolStr>,
        variant_index: MirVariantIndex,
    },
}
