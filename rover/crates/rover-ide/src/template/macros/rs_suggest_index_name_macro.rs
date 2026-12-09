//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/template/macros/RsSuggestIndexNameMacro.kt

use rover_core::psi::element::{AnyRsElement, PsiElement, RsElement};
use rover_core::psi::ext::rs_named_element::RsNamedElement;
use rover_core::resolve::name_resolution::process_local_variables;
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
        _quick: bool,
    ) -> Option<TextResult> {
        if !params.is_empty() {
            return None;
        }
        let db = context.db();
        let pivot = context
            .psi_element_at_start_offset()?
            .ancestor_strict::<AnyRsElement>(db)?;
        let pats = get_pat_binding_names_visible_at(db, &pivot);
        ('i'..='z')
            .map(String::from)
            .find(|name| !pats.contains(name.as_str()))
            .map(TextResult)
    }
}

fn get_pat_binding_names_visible_at(db: &RoverDb, pivot: &impl RsElement) -> FxHashSet<SmolStr> {
    let mut result = FxHashSet::default();
    process_local_variables(db, pivot, |pat_binding| {
        if let Some(name) = pat_binding.name(db) {
            result.insert(name);
        }
    });
    result
}
