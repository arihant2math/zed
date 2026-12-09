//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/template/macros/RsSuggestIndexNameMacro.kt

use rover_core::psi::element::RsElement;
use rover_db::RoverDb;
use rustc_hash::FxHashSet;
use smol_str::SmolStr;

use crate::template::macros::{Expression, ExpressionContext, Macro, TextResult};

/// Suggests the first of the names `i`..`z` not used by a local variable visible at the template.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct RsSuggestIndexNameMacro;

impl Macro for RsSuggestIndexNameMacro {
    fn name(&self) -> &str {
        "rustSuggestIndexName"
    }

    fn presentable_name(&self) -> &str {
        "rustSuggestIndexName()"
    }

    fn calculate_result_with_quick(
        &self,
        params: &[&dyn Expression],
        context: &dyn ExpressionContext,
        quick: bool,
    ) -> Option<TextResult> {
        todo!()
    }
}

fn get_pat_binding_names_visible_at(db: &RoverDb, pivot: &impl RsElement) -> FxHashSet<SmolStr> {
    todo!()
}
