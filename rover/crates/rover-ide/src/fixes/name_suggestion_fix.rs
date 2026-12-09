//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/NameSuggestionFix.kt

use std::fmt;
use std::sync::Arc;

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_syntax::ast_traits::AstNode;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Creates the element replacing the misspelled one from the suggested name.
pub type ElementFactory<N> = Arc<dyn Fn(&str) -> N + Send + Sync>;

/// Replaces an element with the element `element_factory` creates from a suggested name.
#[derive(Clone)]
pub struct NameSuggestionFix<N: AstNode> {
    element: PsiNode<N>,
    new_name: String,
    element_factory: ElementFactory<N>,
}

impl<N: AstNode + Clone + Send + Sync + 'static> NameSuggestionFix<N> {
    pub fn new(
        element: PsiNode<N>,
        new_name: String,
        element_factory: ElementFactory<N>,
    ) -> NameSuggestionFix<N> {
        NameSuggestionFix {
            element,
            new_name,
            element_factory,
        }
    }

    /// A fix for each of `valid_names` other than `name` within the case-sensitive Levenshtein
    /// distance `max_distance` of it.
    pub fn create_applicable(
        element: &PsiNode<N>,
        name: &str,
        valid_names: &[String],
        max_distance: usize,
        element_factory: ElementFactory<N>,
    ) -> Vec<NameSuggestionFix<N>> {
        todo!()
    }
}

impl<N: AstNode> fmt::Debug for NameSuggestionFix<N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NameSuggestionFix")
            .field("element", &self.element)
            .field("new_name", &self.new_name)
            .finish_non_exhaustive()
    }
}

impl<N: AstNode + Clone + Send + Sync + 'static> RsQuickFixBase for NameSuggestionFix<N> {
    type Element = PsiNode<N>;

    fn element(&self) -> &PsiNode<N> {
        &self.element
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.change.name.element", &[])
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.change.to", &[&self.new_name])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<N>) {
        todo!()
    }
}
