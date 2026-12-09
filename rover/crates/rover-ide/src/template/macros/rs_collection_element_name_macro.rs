//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/template/macros/RsCollectionElementNameMacro.kt

use crate::framework::completion::LookupElement;
use crate::template::macros::{Expression, ExpressionContext, Macro, TextResult};

const SUFFIXES: [&str; 2] = ["_list", "_set"];

/// Suggests the name of an element of the collection expression passed as the only parameter.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct RsCollectionElementNameMacro;

impl Macro for RsCollectionElementNameMacro {
    fn name(&self) -> &str {
        "rustCollectionElementName"
    }

    fn presentable_name(&self) -> &str {
        "rustCollectionElementName()"
    }

    fn calculate_result_with_quick(
        &self,
        params: &[&dyn Expression],
        context: &dyn ExpressionContext,
        quick: bool,
    ) -> Option<TextResult> {
        todo!()
    }

    fn calculate_lookup_items(
        &self,
        params: &[&dyn Expression],
        context: &dyn ExpressionContext,
    ) -> Option<Vec<LookupElement>> {
        todo!()
    }
}

fn get_collection_expr_str(
    params: &[&dyn Expression],
    context: &dyn ExpressionContext,
) -> Option<String> {
    todo!()
}

fn unpluralize(name: &str) -> Option<String> {
    todo!()
}
