//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/decl/Matcher.kt

use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind::{self, MACRO_BINDING, MACRO_BINDING_GROUP};
use rover_syntax::generated::nodes::{RsMacroBinding, RsMacroBindingGroup};
use rover_syntax::red::SyntaxElement;

use super::decl_macro_expander::MacroPattern;
use super::fragment_kind::FragmentKind;
use crate::psi::ext::{AnyRsMacroDefinitionBase, RsMacroDefinitionBase};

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
        let body = macro_.macro_body_stubbed(db)?.try_syntax_node(db)?;

        let mut matchers = Vec::new();
        for case in body.macro_case_list() {
            let mut sub_matchers = Vec::new();
            let contents = case
                .macro_pattern()
                .and_then(|pattern| pattern.macro_pattern_contents());
            let macro_pattern = MacroPattern::value_of(contents.as_ref());

            for psi in macro_pattern.pattern() {
                Matcher::add_new_matcher(psi, &mut sub_matchers).ok()?;
            }
            match sub_matchers.len() {
                0 => {}
                1 => matchers.extend(sub_matchers),
                _ => matchers.push(Matcher::Sequence(sub_matchers)),
            }
        }

        Some(Matcher::Choice(matchers))
    }

    fn add_new_matcher(
        node: &SyntaxElement,
        matchers: &mut Vec<Matcher>,
    ) -> Result<(), InvalidPatternException> {
        match (SyntaxKind::from_raw(node.kind()), node) {
            (Some(MACRO_BINDING), SyntaxElement::Node(node)) => {
                let specifier = RsMacroBinding::cast(node.clone())
                    .and_then(|binding| binding.identifier())
                    .ok_or(InvalidPatternException)?;
                let kind =
                    FragmentKind::from_string(specifier.text()).ok_or(InvalidPatternException)?;
                matchers.push(Matcher::Fragment(kind));
            }
            (Some(MACRO_BINDING_GROUP), SyntaxElement::Node(node)) => {
                let group =
                    RsMacroBindingGroup::cast(node.clone()).ok_or(InvalidPatternException)?;
                let mut sub_matchers = Vec::new();
                let contents = group
                    .macro_pattern_contents()
                    .ok_or(InvalidPatternException)?;
                let macro_pattern = MacroPattern::value_of(Some(&contents));
                for sub_psi in macro_pattern.pattern() {
                    Matcher::add_new_matcher(sub_psi, &mut sub_matchers)?;
                }
                let separator = group
                    .macro_binding_group_separator()
                    .and_then(|separator| separator.syntax().first_child_or_token());
                let matcher = if group.mul().is_some() {
                    Matcher::Optional(Box::new(Matcher::Repeat {
                        matchers: sub_matchers,
                        separator,
                    }))
                } else if group.plus().is_some() {
                    Matcher::Repeat {
                        matchers: sub_matchers,
                        separator,
                    }
                } else if group.q().is_some() {
                    Matcher::Optional(Box::new(Matcher::Sequence(sub_matchers)))
                } else {
                    return Err(InvalidPatternException);
                };
                matchers.push(matcher);
            }
            _ => matchers.push(Matcher::Literal(node.clone())),
        }
        Ok(())
    }
}
