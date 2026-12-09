//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/decl/Matcher.kt

use rover_db::RoverDb;
use rover_syntax::red::SyntaxElement;

use super::fragment_kind::FragmentKind;
use crate::psi::ext::AnyRsMacroDefinitionBase;

/// A structural description of the patterns of a `macro_rules!` definition, used to build a
/// [`super::MacroGraph`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Matcher {
    Literal(SyntaxElement),
    Fragment(FragmentKind),
    Optional(Box<Matcher>),
    Choice(Vec<Matcher>),
    Sequence(Vec<Matcher>),
    Repeat {
        matchers: Vec<Matcher>,
        separator: Option<SyntaxElement>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
#[error("invalid macro pattern")]
pub struct InvalidPatternException;

impl Matcher {
    /// Builds a [`Matcher::Choice`] over all the cases of `macro_`, or `None` if the macro has no
    /// body or one of its patterns is invalid.
    pub fn build_for(db: &RoverDb, macro_: &AnyRsMacroDefinitionBase) -> Option<Matcher> {
        todo!()
    }

    fn add_new_matcher(
        node: &SyntaxElement,
        matchers: &mut Vec<Matcher>,
    ) -> Result<(), InvalidPatternException> {
        todo!()
    }
}
