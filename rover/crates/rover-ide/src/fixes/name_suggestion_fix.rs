//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/NameSuggestionFix.kt

use std::fmt;
use std::sync::Arc;

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::syntax_editor::SyntaxEditor;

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
        valid_names
            .iter()
            .filter(|valid_name| {
                valid_name.as_str() != name && levenshtein(valid_name, name) <= max_distance
            })
            .map(|valid_name| {
                NameSuggestionFix::new(element.clone(), valid_name.clone(), element_factory.clone())
            })
            .collect()
    }
}

/// The case-sensitive Levenshtein distance between `str1` and `str2`, in UTF-16 code units.
fn levenshtein(str1: &str, str2: &str) -> usize {
    let str1: Vec<u16> = str1.encode_utf16().collect();
    let str2: Vec<u16> = str2.encode_utf16().collect();
    let mut previous: Vec<usize> = (0..=str2.len()).collect();
    let mut current = vec![0; str2.len() + 1];
    for (i, c1) in str1.iter().enumerate() {
        current[0] = i + 1;
        for (j, c2) in str2.iter().enumerate() {
            let cost = usize::from(c1 != c2);
            current[j + 1] = (previous[j + 1] + 1)
                .min(current[j] + 1)
                .min(previous[j] + cost);
        }
        std::mem::swap(&mut previous, &mut current);
    }
    previous[str2.len()]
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
        let new_element = (self.element_factory)(&self.new_name);
        let mut editor = SyntaxEditor::new(element.syntax(ctx.db));
        editor.replace(element.syntax(ctx.db), new_element.syntax().clone());
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot change the name to `{}`: {error}", self.new_name);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::levenshtein;

    #[test]
    fn levenshtein_distance() {
        assert_eq!(levenshtein("", ""), 0);
        assert_eq!(levenshtein("abc", ""), 3);
        assert_eq!(levenshtein("kitten", "sitting"), 3);
        assert_eq!(levenshtein("Foo", "foo"), 1);
        assert_eq!(levenshtein("derive", "derive"), 0);
    }
}
