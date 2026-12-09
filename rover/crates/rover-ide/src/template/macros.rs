use rover_core::psi::element::{PsiNode, RsNode};
use rover_db::RoverDb;

use crate::framework::completion::LookupElement;

pub mod rs_collection_element_name_macro;
pub use self::rs_collection_element_name_macro::*;
pub mod rs_suggest_index_name_macro;
pub use self::rs_suggest_index_name_macro::*;

/// The text value of a template expression, IntelliJ's `TextResult`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TextResult(pub String);

impl TextResult {
    pub fn new(text: impl Into<String>) -> TextResult {
        TextResult(text.into())
    }
}

impl std::fmt::Display for TextResult {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// The place a live template is expanded at, IntelliJ's `ExpressionContext`.
pub trait ExpressionContext {
    fn db(&self) -> &RoverDb;

    /// The element at the offset the template starts at.
    fn psi_element_at_start_offset(&self) -> Option<PsiNode<RsNode>>;
}

/// A parameter of a template macro, IntelliJ's `Expression`.
pub trait Expression {
    fn calculate_result(&self, context: &dyn ExpressionContext) -> Option<TextResult>;
}

/// A function usable in live template variable expressions, IntelliJ's `Macro` implemented via
/// `MacroBase`.
pub trait Macro {
    fn name(&self) -> &str;

    fn presentable_name(&self) -> &str;

    fn default_value(&self) -> &str {
        "a"
    }

    /// IntelliJ's `MacroBase.calculateResult(params, context, quick)`.
    fn calculate_result_with_quick(
        &self,
        params: &[&dyn Expression],
        context: &dyn ExpressionContext,
        quick: bool,
    ) -> Option<TextResult>;

    fn calculate_result(
        &self,
        params: &[&dyn Expression],
        context: &dyn ExpressionContext,
    ) -> Option<TextResult> {
        self.calculate_result_with_quick(params, context, false)
    }

    fn calculate_quick_result(
        &self,
        params: &[&dyn Expression],
        context: &dyn ExpressionContext,
    ) -> Option<TextResult> {
        self.calculate_result_with_quick(params, context, true)
    }

    fn calculate_lookup_items(
        &self,
        _params: &[&dyn Expression],
        _context: &dyn ExpressionContext,
    ) -> Option<Vec<LookupElement>> {
        None
    }
}
