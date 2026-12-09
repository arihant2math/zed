//! The structural difference of two syntax trees, IntelliJ's `DiffTree` with the comparator of
//! `PsiBuilderImpl`: the changes a reparse makes to the old tree, as reported by PSI events.

use crate::red::{SyntaxElement, SyntaxNode};
use rover_base::text::TextSize;

const CHANGE_PARENT_VERSUS_CHILDREN_THRESHOLD: usize = 20;

/// An elementary change of the old tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TreeChange {
    /// `old` was replaced by `new`.
    Replaced {
        old: SyntaxElement,
        new: SyntaxElement,
    },
    /// `old` was removed from `old_parent`.
    Deleted {
        old_parent: SyntaxNode,
        old: SyntaxElement,
    },
    /// `new` was inserted into `old_parent` as the child number `pos`.
    Inserted {
        old_parent: SyntaxNode,
        new: SyntaxElement,
        pos: usize,
    },
}

/// The changes turning the tree of `old_root` into the tree of `new_root`.
pub fn diff_trees(old_root: &SyntaxNode, new_root: &SyntaxNode) -> Vec<TreeChange> {
    let old_text = old_root.text();
    let new_text = new_root.text();
    let equal_prefix = old_text
        .bytes()
        .zip(new_text.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    let diff = DiffTree {
        old_start: old_root.text_range().start(),
        new_start: new_root.text_range().start(),
        equal_prefix: TextSize::new(u32::try_from(equal_prefix).unwrap_or(u32::MAX)),
    };
    let mut changes = Vec::new();
    diff.build(
        &SyntaxElement::Node(old_root.clone()),
        &SyntaxElement::Node(new_root.clone()),
        Some(&mut changes),
    );
    changes
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum CompareResult {
    /// 100% equal.
    Equal,
    /// The kinds are equal, but the elements are nodes whose children differ.
    DrillDownNeeded,
    /// Only the kinds are equal.
    TypeOnly,
    /// 100% different.
    NotEqual,
}

/// The result of matching the next three children of the old and of the new parent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ThreeElementMatchResult {
    /// The first children match completely.
    FullStartMatch,
    /// The first children match well, the old one is kept.
    DrillDownStartMatch,
    /// The first old child is replaced by the first new one.
    ReplaceStart,
    /// The first one or two new children don't match, they are inserted.
    SkipNew1,
    SkipNew2,
    /// The first one or two old children don't match, they are deleted.
    SkipOld1,
    SkipOld2,
    /// Nothing in the scope of three children matches the first children.
    NoMatch,
}

impl ThreeElementMatchResult {
    fn skip_new_count(self) -> usize {
        match self {
            ThreeElementMatchResult::SkipNew1 => 1,
            ThreeElementMatchResult::SkipNew2 => 2,
            _ => 0,
        }
    }

    fn skip_old_count(self) -> usize {
        match self {
            ThreeElementMatchResult::SkipOld1 => 1,
            ThreeElementMatchResult::SkipOld2 => 2,
            _ => 0,
        }
    }

    fn has_start_match(self) -> bool {
        matches!(
            self,
            ThreeElementMatchResult::FullStartMatch
                | ThreeElementMatchResult::DrillDownStartMatch
                | ThreeElementMatchResult::ReplaceStart
        )
    }
}

struct DiffTree {
    old_start: TextSize,
    new_start: TextSize,
    /// The length of the common prefix of the old and the new root texts.
    equal_prefix: TextSize,
}

fn children(element: &SyntaxElement) -> Vec<SyntaxElement> {
    match element {
        SyntaxElement::Node(node) => node.children_with_tokens().collect(),
        SyntaxElement::Token(_) => Vec::new(),
    }
}

fn text_eq(old: &SyntaxElement, new: &SyntaxElement) -> bool {
    match (old, new) {
        (SyntaxElement::Token(old), SyntaxElement::Token(new)) => old.text() == new.text(),
        _ => old.text_range().len() == new.text_range().len() && old.text() == new.text(),
    }
}

impl DiffTree {
    fn build(
        &self,
        old: &SyntaxElement,
        new: &SyntaxElement,
        mut changes: Option<&mut Vec<TreeChange>>,
    ) -> CompareResult {
        let old_children = children(old);
        let new_children = children(new);
        let (old_size, new_size) = (old_children.len(), new_children.len());

        if old_size.abs_diff(new_size) > CHANGE_PARENT_VERSUS_CHILDREN_THRESHOLD {
            push(&mut changes, || TreeChange::Replaced {
                old: old.clone(),
                new: new.clone(),
            });
            return CompareResult::NotEqual;
        }
        if old_size == 0 && new_size == 0 {
            if old.kind() != new.kind() || !text_eq(old, new) {
                push(&mut changes, || TreeChange::Replaced {
                    old: old.clone(),
                    new: new.clone(),
                });
                return CompareResult::NotEqual;
            }
            return CompareResult::Equal;
        }

        let min_size = old_size.min(new_size);
        let mut suffix_length =
            self.match_children(old, &old_children, new, &new_children, true, min_size);
        // For equal sizes, one element less has to be compared because it was already checked by
        // the (unsuccessful) suffix match
        let max_prefix_length = min_size
            - suffix_length
            - usize::from(old_size == new_size && suffix_length < min_size);
        let prefix_length = self.match_children(
            old,
            &old_children,
            new,
            &new_children,
            false,
            max_prefix_length,
        );

        if old_size == new_size && suffix_length + prefix_length == old_size {
            return CompareResult::Equal;
        }
        let Some(changes) = changes else {
            return CompareResult::NotEqual;
        };
        let SyntaxElement::Node(old_parent) = old else {
            unreachable!("tokens have no children");
        };
        let mut old_index = prefix_length;
        let mut new_index = prefix_length;
        while old_index < old_size - suffix_length || new_index < new_size - suffix_length {
            let vicinity_match = self.match_next_3_children(
                &old_children,
                &new_children,
                old_index,
                new_index,
                old_size - suffix_length,
                new_size - suffix_length,
            );
            if vicinity_match.has_start_match() {
                match vicinity_match {
                    ThreeElementMatchResult::DrillDownStartMatch => {
                        self.build(
                            &old_children[old_index],
                            &new_children[new_index],
                            Some(&mut *changes),
                        );
                    }
                    ThreeElementMatchResult::ReplaceStart => changes.push(TreeChange::Replaced {
                        old: old_children[old_index].clone(),
                        new: new_children[new_index].clone(),
                    }),
                    _ => {}
                }
                old_index += 1;
                new_index += 1;
            } else if vicinity_match != ThreeElementMatchResult::NoMatch {
                for _ in 0..vicinity_match.skip_old_count() {
                    changes.push(TreeChange::Deleted {
                        old_parent: old_parent.clone(),
                        old: old_children[old_index].clone(),
                    });
                    old_index += 1;
                }
                for _ in 0..vicinity_match.skip_new_count() {
                    changes.push(TreeChange::Inserted {
                        old_parent: old_parent.clone(),
                        new: new_children[new_index].clone(),
                        pos: new_index,
                    });
                    new_index += 1;
                }
            } else {
                // Last resort: maybe the last elements are more similar?
                let suffix_match = self.match_last_children(
                    changes,
                    &old_children[old_index..old_size - suffix_length],
                    &new_children[new_index..new_size - suffix_length],
                );
                if suffix_match > 0 {
                    suffix_length += suffix_match;
                } else {
                    changes.push(TreeChange::Replaced {
                        old: old_children[old_index].clone(),
                        new: new_children[new_index].clone(),
                    });
                    old_index += 1;
                    new_index += 1;
                }
            }
        }
        CompareResult::NotEqual
    }

    fn match_next_3_children(
        &self,
        old_children: &[SyntaxElement],
        new_children: &[SyntaxElement],
        old_index: usize,
        new_index: usize,
        old_limit: usize,
        new_limit: usize,
    ) -> ThreeElementMatchResult {
        use ThreeElementMatchResult::*;

        if old_index >= old_limit {
            return SkipNew1;
        }
        if new_index >= new_limit {
            return SkipOld1;
        }
        let old_child = |offset: usize| {
            (old_index + offset < old_limit).then(|| &old_children[old_index + offset])
        };
        let new_child = |offset: usize| {
            (new_index + offset < new_limit).then(|| &new_children[new_index + offset])
        };

        let c11 = looks_equal(old_child(0), new_child(0));
        match c11 {
            CompareResult::Equal => return FullStartMatch,
            CompareResult::DrillDownNeeded => return DrillDownStartMatch,
            _ => {}
        }
        let c12 = looks_equal(old_child(0), new_child(1));
        if c12 <= CompareResult::DrillDownNeeded {
            return SkipNew1;
        }
        let c21 = looks_equal(old_child(1), new_child(0));
        if c21 <= CompareResult::DrillDownNeeded {
            return SkipOld1;
        }
        if c11 == CompareResult::TypeOnly {
            return ReplaceStart;
        }
        if c12 == CompareResult::TypeOnly {
            return SkipNew1;
        }
        if c21 == CompareResult::TypeOnly {
            return SkipOld1;
        }

        // Check whether two children are inserted or deleted (which is frequently the case when
        // e.g. an item is inserted together with the trailing whitespace). A skip of two children
        // needs a better match than the match of the third children
        let c33 = looks_equal(old_child(2), new_child(2));
        let c13 = looks_equal(old_child(0), new_child(2));
        if c13 != CompareResult::NotEqual && c13 < c33 {
            return SkipNew2;
        }
        let c31 = looks_equal(old_child(2), new_child(0));
        if c31 != CompareResult::NotEqual && c31 < c33 {
            return SkipOld2;
        }
        NoMatch
    }

    /// Matches the last children of `old_children` and `new_children` and returns their count.
    fn match_last_children(
        &self,
        changes: &mut Vec<TreeChange>,
        old_children: &[SyntaxElement],
        new_children: &[SyntaxElement],
    ) -> usize {
        let mut len = 0;
        for (old, new) in old_children.iter().rev().zip(new_children.iter().rev()) {
            match looks_equal(Some(old), Some(new)) {
                CompareResult::NotEqual => break,
                CompareResult::DrillDownNeeded => {
                    self.build(old, new, Some(&mut *changes));
                }
                CompareResult::TypeOnly => changes.push(TreeChange::Replaced {
                    old: old.clone(),
                    new: new.clone(),
                }),
                CompareResult::Equal => {}
            }
            len += 1;
        }
        len
    }

    /// The number of equal children from the start (or from the end if `from_end`), at most
    /// `max_length`.
    fn match_children(
        &self,
        old_parent: &SyntaxElement,
        old_children: &[SyntaxElement],
        new_parent: &SyntaxElement,
        new_children: &[SyntaxElement],
        from_end: bool,
        max_length: usize,
    ) -> usize {
        let parents_have_same_start = old_parent.text_range().start() - self.old_start
            == new_parent.text_range().start() - self.new_start;
        let mut length = 0;
        while length < max_length {
            let (old, new) = if from_end {
                (
                    &old_children[old_children.len() - 1 - length],
                    &new_children[new_children.len() - 1 - length],
                )
            } else {
                (&old_children[length], &new_children[length])
            };
            let mut result = looks_equal(Some(old), Some(new));
            if result == CompareResult::DrillDownNeeded {
                let old_range = old.text_range() - self.old_start;
                let new_range = new.text_range() - self.new_start;
                if from_end
                    && new_range.start() != old_range.start()
                    && parents_have_same_start
                    && old_range.end().min(new_range.end()) <= self.equal_prefix
                {
                    // The prefix match keeps the child at the same offset
                    break;
                }
                result = if text_eq(old, new) {
                    self.build(old, new, None)
                } else {
                    CompareResult::NotEqual
                };
            }
            if result != CompareResult::Equal {
                break;
            }
            length += 1;
        }
        length
    }
}

fn push(changes: &mut Option<&mut Vec<TreeChange>>, change: impl FnOnce() -> TreeChange) {
    if let Some(changes) = changes {
        changes.push(change());
    }
}

/// `DiffTree.looksEqual` with `PsiBuilderImpl.MyComparator.deepEqual`.
fn looks_equal(old: Option<&SyntaxElement>, new: Option<&SyntaxElement>) -> CompareResult {
    let (Some(old), Some(new)) = (old, new) else {
        return CompareResult::NotEqual;
    };
    if old.kind() != new.kind() {
        return CompareResult::NotEqual;
    }
    match (old, new) {
        (SyntaxElement::Node(old), SyntaxElement::Node(new)) => {
            match (old.error_message(), new.error_message()) {
                (Some(old_message), Some(new_message)) if old_message != new_message => {
                    CompareResult::TypeOnly
                }
                (Some(_), None) | (None, Some(_)) => CompareResult::TypeOnly,
                _ if old.green() == new.green() => CompareResult::Equal,
                _ => CompareResult::DrillDownNeeded,
            }
        }
        _ if text_eq(old, new) => CompareResult::Equal,
        _ => CompareResult::TypeOnly,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generated::SyntaxKind;
    use crate::parser::parse_file_with_origin;
    use crate::red::TreeOrigin;

    fn parse(text: &str) -> SyntaxNode {
        parse_file_with_origin(text, TreeOrigin::synthetic()).syntax_node()
    }

    fn kind_name(element: &SyntaxElement) -> String {
        format!("{:?}", SyntaxKind::from_raw(element.kind()).unwrap())
    }

    fn diff(old: &str, new: &str) -> Vec<String> {
        diff_trees(&parse(old), &parse(new))
            .into_iter()
            .map(|change| match change {
                TreeChange::Replaced { old, new } => {
                    format!(
                        "replaced {} `{old}` with {} `{new}`",
                        kind_name(&old),
                        kind_name(&new)
                    )
                }
                TreeChange::Deleted { old, .. } => format!("deleted {} `{old}`", kind_name(&old)),
                TreeChange::Inserted { new, .. } => {
                    format!("inserted {} `{new}`", kind_name(&new))
                }
            })
            .collect()
    }

    #[test]
    fn equal_trees() {
        assert!(diff("fn foo() { 1 }", "fn foo() { 1 }").is_empty());
    }

    #[test]
    fn token_change() {
        assert_eq!(
            diff("fn foo() { 1 }", "fn foo() { 2 }"),
            ["replaced INTEGER_LITERAL `1` with INTEGER_LITERAL `2`"]
        );
    }

    #[test]
    fn item_insertion() {
        assert_eq!(
            diff("fn foo() {}\n", "fn foo() {}\nstruct S;\n"),
            [
                "inserted WHITE_SPACE `\n`",
                "inserted STRUCT_ITEM `struct S;`"
            ]
        );
    }

    #[test]
    fn item_replacement() {
        assert_eq!(
            diff("fn foo() { fn bar() {} }", "fn foo() { pfn bar() {} }")
                .first()
                .map(String::as_str),
            Some("replaced FUNCTION `fn bar() {}` with EXPR_STMT `pfn`")
        );
    }
}
