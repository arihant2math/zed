use std::fmt;
use std::sync::Arc;

use rover_base::user_data::{Key, UserDataMap};

use crate::ast_traits::AstNode;
use crate::green::RawSyntaxKind;
use crate::red::{Direction, SyntaxElement};
use crate::token_set::TokenSet;

/// Data shared between the conditions of one pattern match, IntelliJ's `ProcessingContext`.
#[derive(Default)]
pub struct ProcessingContext {
    data: UserDataMap,
}

impl ProcessingContext {
    pub fn new() -> ProcessingContext {
        ProcessingContext::default()
    }

    pub fn get<T: Send + Sync + 'static>(&self, key: &Key<T>) -> Option<Arc<T>> {
        self.data.get(key)
    }

    pub fn put<T: Send + Sync + 'static>(&self, key: &Key<T>, value: T) {
        self.data.put(key, value);
    }
}

type Condition = dyn Fn(&SyntaxElement, &ProcessingContext) -> bool + Send + Sync;

/// A composable predicate over syntax elements, replacing IntelliJ's `PsiElementPattern`.
#[derive(Clone)]
pub struct PsiPattern {
    name: Arc<str>,
    condition: Arc<Condition>,
}

/// Matches any element, IntelliJ's `psiElement()`.
pub fn psi_element() -> PsiPattern {
    PsiPattern::new("psiElement", |_, _| true)
}

/// Matches elements of `kind`, IntelliJ's `psiElement(IElementType)`.
pub fn psi_element_of_kind(kind: RawSyntaxKind) -> PsiPattern {
    psi_element().with_element_type(kind)
}

/// Matches nodes castable to `N`, IntelliJ's `psiElement<N>()`.
pub fn psi_element_of<N: AstNode>() -> PsiPattern {
    PsiPattern::new(std::any::type_name::<N>(), |element, _| {
        element
            .as_node()
            .is_some_and(|node| N::can_cast(node.kind()))
    })
}

/// Matches elements matched by any of `patterns`, IntelliJ's `StandardPatterns.or`.
pub fn or(patterns: impl IntoIterator<Item = PsiPattern>) -> PsiPattern {
    let patterns: Vec<PsiPattern> = patterns.into_iter().collect();
    PsiPattern::new("or", move |element, context| {
        patterns
            .iter()
            .any(|pattern| pattern.accepts_in(element, context))
    })
}

/// Matches elements matched by all of `patterns`, IntelliJ's `StandardPatterns.and`.
pub fn and(patterns: impl IntoIterator<Item = PsiPattern>) -> PsiPattern {
    let patterns: Vec<PsiPattern> = patterns.into_iter().collect();
    PsiPattern::new("and", move |element, context| {
        patterns
            .iter()
            .all(|pattern| pattern.accepts_in(element, context))
    })
}

/// Matches elements not matched by `pattern`, IntelliJ's `StandardPatterns.not`.
pub fn not(pattern: PsiPattern) -> PsiPattern {
    PsiPattern::new("not", move |element, context| {
        !pattern.accepts_in(element, context)
    })
}

impl PsiPattern {
    pub fn new(
        name: &str,
        condition: impl Fn(&SyntaxElement, &ProcessingContext) -> bool + Send + Sync + 'static,
    ) -> PsiPattern {
        PsiPattern {
            name: name.into(),
            condition: Arc::new(condition),
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn accepts(&self, element: &SyntaxElement) -> bool {
        self.accepts_in(element, &ProcessingContext::new())
    }

    pub fn accepts_in(&self, element: &SyntaxElement, context: &ProcessingContext) -> bool {
        (self.condition)(element, context)
    }

    fn and_condition(
        self,
        name: &str,
        condition: impl Fn(&SyntaxElement, &ProcessingContext) -> bool + Send + Sync + 'static,
    ) -> PsiPattern {
        let name = format!("{}.{name}", self.name);
        PsiPattern::new(&name, move |element, context| {
            self.accepts_in(element, context) && condition(element, context)
        })
    }

    /// Adds a named condition, IntelliJ's `with(PatternCondition)`.
    pub fn with(
        self,
        name: &str,
        condition: impl Fn(&SyntaxElement) -> bool + Send + Sync + 'static,
    ) -> PsiPattern {
        self.and_condition(name, move |element, _| condition(element))
    }

    /// Adds a named condition that can read or record data in the processing context.
    pub fn with_context(
        self,
        name: &str,
        condition: impl Fn(&SyntaxElement, &ProcessingContext) -> bool + Send + Sync + 'static,
    ) -> PsiPattern {
        self.and_condition(name, condition)
    }

    pub fn and(self, other: PsiPattern) -> PsiPattern {
        self.and_condition("and", move |element, context| {
            other.accepts_in(element, context)
        })
    }

    pub fn and_not(self, other: PsiPattern) -> PsiPattern {
        self.and_condition("andNot", move |element, context| {
            !other.accepts_in(element, context)
        })
    }

    pub fn or(self, other: PsiPattern) -> PsiPattern {
        or([self, other])
    }

    pub fn with_element_type(self, kind: RawSyntaxKind) -> PsiPattern {
        self.and_condition("withElementType", move |element, _| element.kind() == kind)
    }

    pub fn with_element_type_in(self, kinds: TokenSet) -> PsiPattern {
        self.and_condition("withElementType", move |element, _| {
            kinds.contains(element.kind())
        })
    }

    pub fn with_text(self, text: &str) -> PsiPattern {
        let text = text.to_owned();
        self.and_condition("withText", move |element, _| match element {
            SyntaxElement::Node(node) => node.text() == text,
            SyntaxElement::Token(token) => token.text() == text,
        })
    }

    pub fn with_parent(self, pattern: PsiPattern) -> PsiPattern {
        self.with_super_parent(1, pattern)
    }

    /// Requires the ancestor `level` steps up to exist and match `pattern`.
    pub fn with_super_parent(self, level: usize, pattern: PsiPattern) -> PsiPattern {
        let name = if level == 1 {
            "withParent"
        } else {
            "withSuperParent"
        };
        self.and_condition(name, move |element, context| {
            let mut current = element.clone();
            for _ in 0..level {
                match current.parent() {
                    Some(parent) => current = parent.into(),
                    None => return false,
                }
            }
            pattern.accepts_in(&current, context)
        })
    }

    /// Requires the element itself or one of its ancestors to match `pattern`.
    pub fn inside(self, pattern: PsiPattern) -> PsiPattern {
        self.inside_impl(false, pattern)
    }

    /// Requires one of the ancestors of the element to match `pattern`.
    pub fn inside_strict(self, pattern: PsiPattern) -> PsiPattern {
        self.inside_impl(true, pattern)
    }

    fn inside_impl(self, strict: bool, pattern: PsiPattern) -> PsiPattern {
        self.and_condition("inside", move |element, context| {
            let mut current = if strict {
                element.parent().map(SyntaxElement::from)
            } else {
                Some(element.clone())
            };
            while let Some(element) = current {
                if pattern.accepts_in(&element, context) {
                    return true;
                }
                current = element.parent().map(SyntaxElement::from);
            }
            false
        })
    }

    /// Requires the element itself or one of its ancestors at most `levels_up` steps up to
    /// match `pattern`.
    pub fn with_ancestor(self, levels_up: usize, pattern: PsiPattern) -> PsiPattern {
        self.and_condition("withAncestor", move |element, context| {
            let mut current = element.clone();
            for _ in 0..=levels_up {
                if pattern.accepts_in(&current, context) {
                    return true;
                }
                match current.parent() {
                    Some(parent) => current = parent.into(),
                    None => break,
                }
            }
            false
        })
    }

    /// Requires a direct child (node or token) matching `pattern`.
    pub fn with_child(self, pattern: PsiPattern) -> PsiPattern {
        self.and_condition("withChild", move |element, context| {
            element.as_node().is_some_and(|node| {
                node.children_with_tokens()
                    .any(|child| pattern.accepts_in(&child, context))
            })
        })
    }

    pub fn with_first_child(self, pattern: PsiPattern) -> PsiPattern {
        self.and_condition("withFirstChild", move |element, context| {
            element
                .as_node()
                .and_then(|node| node.first_child_or_token())
                .is_some_and(|child| pattern.accepts_in(&child, context))
        })
    }

    pub fn with_last_child(self, pattern: PsiPattern) -> PsiPattern {
        self.and_condition("withLastChild", move |element, context| {
            element
                .as_node()
                .and_then(|node| node.last_child_or_token())
                .is_some_and(|child| pattern.accepts_in(&child, context))
        })
    }

    /// Requires the first previous sibling not matched by `skip` to match `pattern`.
    pub fn with_prev_sibling_skipping(self, skip: PsiPattern, pattern: PsiPattern) -> PsiPattern {
        self.and_condition("withPrevSiblingSkipping", move |element, _| {
            element
                .siblings_with_tokens(Direction::Prev)
                .skip(1)
                .find(|sibling| !skip.accepts(sibling))
                .is_some_and(|sibling| pattern.accepts(&sibling))
        })
    }

    /// Requires the first previous leaf not matched by `skip` to match `pattern`.
    pub fn with_prev_leaf_skipping(self, skip: PsiPattern, pattern: PsiPattern) -> PsiPattern {
        self.and_condition("withPrevLeafSkipping", move |element, _| {
            std::iter::successors(element.prev_token(), |token| token.prev_token())
                .map(SyntaxElement::from)
                .find(|leaf| !skip.accepts(leaf))
                .is_some_and(|leaf| pattern.accepts(&leaf))
        })
    }

    /// Requires the first non-empty previous leaf not matched by `skip` to match `pattern`,
    /// IntelliJ's `afterLeafSkipping`.
    pub fn after_leaf_skipping(self, skip: PsiPattern, pattern: PsiPattern) -> PsiPattern {
        self.and_condition("afterLeafSkipping", move |element, context| {
            std::iter::successors(element.prev_token(), |token| token.prev_token())
                .filter(|token| !token.text().is_empty())
                .map(SyntaxElement::from)
                .find(|leaf| !skip.accepts_in(leaf, context))
                .is_some_and(|leaf| pattern.accepts_in(&leaf, context))
        })
    }

    /// Requires the first non-empty next leaf not matched by `skip` to match `pattern`,
    /// IntelliJ's `beforeLeafSkipping`.
    pub fn before_leaf_skipping(self, skip: PsiPattern, pattern: PsiPattern) -> PsiPattern {
        self.and_condition("beforeLeafSkipping", move |element, context| {
            std::iter::successors(element.next_token(), |token| token.next_token())
                .filter(|token| !token.text().is_empty())
                .map(SyntaxElement::from)
                .find(|leaf| !skip.accepts_in(leaf, context))
                .is_some_and(|leaf| pattern.accepts_in(&leaf, context))
        })
    }

    /// Records the matched element in the processing context, IntelliJ's `save(key)`.
    pub fn save(self, key: Key<SyntaxElement>) -> PsiPattern {
        self.and_condition("save", move |element, context| {
            context.put(&key, element.clone());
            true
        })
    }
}

impl fmt::Debug for PsiPattern {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PsiPattern({})", self.name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast_traits::tests::{Item, List};
    use crate::green::tests::{COMMA, IDENT, ITEM, LIST, ROOT, WHITESPACE, sample_tree};
    use crate::red::SyntaxNode;

    fn elements() -> Vec<SyntaxElement> {
        SyntaxNode::new_detached(sample_tree())
            .descendants_with_tokens()
            .collect()
    }

    fn find(text: &str, kind: RawSyntaxKind) -> SyntaxElement {
        elements()
            .into_iter()
            .find(|element| element.kind() == kind && element.text() == text)
            .unwrap()
    }

    #[test]
    fn element_types() {
        let b = find("b", IDENT);
        assert!(psi_element().accepts(&b));
        assert!(psi_element_of_kind(IDENT).accepts(&b));
        assert!(!psi_element_of_kind(COMMA).accepts(&b));
        assert!(psi_element_of::<Item>().accepts(&find("b", ITEM)));
        assert!(!psi_element_of::<Item>().accepts(&b));
        assert!(psi_element().with_text("a, b").accepts(&find("a, b", LIST)));
        assert!(
            psi_element()
                .with_element_type_in(TokenSet::new(&[COMMA, IDENT]))
                .accepts(&b)
        );
    }

    #[test]
    fn parents_and_ancestors() {
        let b = find("b", IDENT);
        let c = find("c", IDENT);
        let item = psi_element_of::<Item>();
        let list = psi_element_of::<List>();
        assert!(psi_element().with_parent(item.clone()).accepts(&b));
        assert!(!psi_element().with_parent(item.clone()).accepts(&c));
        assert!(psi_element().with_super_parent(2, list.clone()).accepts(&b));
        assert!(
            !psi_element()
                .with_super_parent(4, psi_element())
                .accepts(&b)
        );
        assert!(psi_element().inside(list.clone()).accepts(&b));
        assert!(!psi_element().inside(list.clone()).accepts(&c));
        assert!(
            psi_element()
                .inside(list.clone())
                .accepts(&find("a, b", LIST))
        );
        assert!(
            !psi_element()
                .inside_strict(list.clone())
                .accepts(&find("a, b", LIST))
        );
        assert!(psi_element().with_ancestor(2, list.clone()).accepts(&b));
        assert!(!psi_element().with_ancestor(1, list).accepts(&b));
    }

    #[test]
    fn children_and_siblings() {
        let whitespace = psi_element_of_kind(WHITESPACE);
        let list = find("a, b", LIST);
        assert!(
            psi_element()
                .with_child(psi_element_of_kind(COMMA))
                .accepts(&list)
        );
        assert!(
            psi_element()
                .with_first_child(psi_element_of::<Item>())
                .accepts(&list)
        );
        assert!(
            psi_element()
                .with_last_child(psi_element_of_kind(IDENT))
                .accepts(&find("a, b c", ROOT))
        );
        let second_item = find("b", ITEM);
        let after_comma = psi_element()
            .with_prev_sibling_skipping(whitespace.clone(), psi_element_of_kind(COMMA));
        assert!(after_comma.accepts(&second_item));
        assert!(!after_comma.accepts(&find("a", ITEM)));
        let c = find("c", IDENT);
        assert!(
            psi_element()
                .with_prev_leaf_skipping(whitespace.clone(), psi_element().with_text("b"))
                .accepts(&c)
        );
        assert!(
            psi_element()
                .after_leaf_skipping(whitespace.clone(), psi_element().with_text("b"))
                .accepts(&c)
        );
        assert!(
            psi_element()
                .before_leaf_skipping(whitespace, psi_element().with_text("c"))
                .accepts(&find("b", IDENT))
        );
    }

    #[test]
    fn combinators_and_context() {
        const SAVED: Key<SyntaxElement> = Key::new("saved");
        let b = find("b", IDENT);
        let ident = psi_element_of_kind(IDENT);
        let comma = psi_element_of_kind(COMMA);
        assert!(ident.clone().or(comma.clone()).accepts(&b));
        assert!(or([comma.clone(), ident.clone()]).accepts(&b));
        assert!(!and([comma.clone(), ident.clone()]).accepts(&b));
        assert!(ident.clone().and(psi_element().with_text("b")).accepts(&b));
        assert!(
            !ident
                .clone()
                .and_not(psi_element().with_text("b"))
                .accepts(&b)
        );
        assert!(not(comma).accepts(&b));
        assert!(
            ident
                .clone()
                .with("is b", |element| element.text() == "b")
                .accepts(&b)
        );

        let pattern = psi_element()
            .with_parent(psi_element_of::<Item>().save(SAVED))
            .with_context("saved parent", |_, context| context.get(&SAVED).is_some());
        let context = ProcessingContext::new();
        assert!(pattern.accepts_in(&b, &context));
        assert_eq!(context.get(&SAVED).unwrap().kind(), ITEM);
        assert!(pattern.name().ends_with("saved parent"));
    }
}
