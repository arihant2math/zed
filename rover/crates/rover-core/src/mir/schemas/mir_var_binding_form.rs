//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/schemas/MirVarBindingForm.kt

use crate::mir::schemas::{MirBindingMode, MirPlace, MirSpan};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MirVarBindingForm {
    pub binding_mode: MirBindingMode,
    pub ty_info: Option<MirSpan>,
    pub match_place: Option<(Option<MirPlace>, MirSpan)>,
    pub pattern_source: MirSpan,
}

impl MirVarBindingForm {
    pub fn new(
        binding_mode: MirBindingMode,
        ty_info: Option<MirSpan>,
        match_place: Option<(Option<MirPlace>, MirSpan)>,
        pattern_source: MirSpan,
    ) -> MirVarBindingForm {
        MirVarBindingForm {
            binding_mode,
            ty_info,
            match_place,
            pattern_source,
        }
    }
}
