//! Filterset expressions of `cargo nextest`, the `-E` option selecting the tests to run.

use std::{fmt, ops};

use indexmap::IndexMap;

use crate::runconfig::nextest::events::NextestTestId;

/// How a filterset predicate matches a name. The prefix is always written, so that names are
/// never interpreted with the default matcher of the predicate.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum NameMatcher {
    /// `=name`
    Equal(String),
    /// `~name`
    Contains(String),
    /// `/regex/`
    Regex(String),
}

impl fmt::Display for NameMatcher {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NameMatcher::Equal(name) => write!(f, "={}", escape(name)),
            NameMatcher::Contains(name) => write!(f, "~{}", escape(name)),
            NameMatcher::Regex(regex) => write!(f, "/{}/", regex.replace('/', "\\/")),
        }
    }
}

/// Escapes the characters that end a name or start an escape sequence.
fn escape(name: &str) -> String {
    let mut escaped = String::with_capacity(name.len());
    for c in name.chars() {
        match c {
            '\\' | ')' | ',' | '/' => {
                escaped.push('\\');
                escaped.push(c);
            }
            '\n' => escaped.push_str("\\n"),
            '\r' => escaped.push_str("\\r"),
            '\t' => escaped.push_str("\\t"),
            _ => escaped.push(c),
        }
    }
    escaped
}

/// A filterset expression, rendered with the parentheses its operators need.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum NextestFilter {
    Test(NameMatcher),
    Package(NameMatcher),
    BinaryId(NameMatcher),
    Not(Box<NextestFilter>),
    And(Vec<NextestFilter>),
    Or(Vec<NextestFilter>),
}

impl NextestFilter {
    /// The test named exactly `name`, e.g. `tests::parses_header`.
    pub fn test_equal(name: &str) -> NextestFilter {
        NextestFilter::Test(NameMatcher::Equal(name.to_owned()))
    }

    /// The tests whose name contains `name`, the matching of `cargo test <name>`.
    pub fn test_contains(name: &str) -> NextestFilter {
        NextestFilter::Test(NameMatcher::Contains(name.to_owned()))
    }

    /// The tests of the binary with the ID `binary_id`, e.g. `http::bin/server`.
    pub fn binary_id(binary_id: &str) -> NextestFilter {
        NextestFilter::BinaryId(NameMatcher::Equal(binary_id.to_owned()))
    }

    pub fn package(name: &str) -> NextestFilter {
        NextestFilter::Package(NameMatcher::Equal(name.to_owned()))
    }

    pub fn and(self, other: NextestFilter) -> NextestFilter {
        match self {
            NextestFilter::And(mut operands) => {
                operands.push(other);
                NextestFilter::And(operands)
            }
            filter => NextestFilter::And(vec![filter, other]),
        }
    }

    pub fn or(self, other: NextestFilter) -> NextestFilter {
        match self {
            NextestFilter::Or(mut operands) => {
                operands.push(other);
                NextestFilter::Or(operands)
            }
            filter => NextestFilter::Or(vec![filter, other]),
        }
    }

    /// The union of `filters`, `None` if there are none.
    pub fn any_of(filters: impl IntoIterator<Item = NextestFilter>) -> Option<NextestFilter> {
        filters.into_iter().reduce(NextestFilter::or)
    }

    /// Selects exactly `tests`, e.g. the failed tests of a previous run:
    /// `binary_id(=http) & (test(=a) | test(=b)) | binary_id(=http::api) & test(=c)`. Tests
    /// of an unknown binary are only selected by name.
    pub fn exactly<'a>(
        tests: impl IntoIterator<Item = &'a NextestTestId>,
    ) -> Option<NextestFilter> {
        let mut by_binary: IndexMap<&str, Vec<&str>> = IndexMap::new();
        for test in tests {
            let names = by_binary.entry(test.binary_id.as_str()).or_default();
            if !names.contains(&test.test_name.as_str()) {
                names.push(&test.test_name);
            }
        }
        NextestFilter::any_of(by_binary.into_iter().map(|(binary_id, names)| {
            let names = NextestFilter::any_of(names.into_iter().map(NextestFilter::test_equal))
                .expect("invariant: every binary has a test");
            if binary_id.is_empty() {
                names
            } else {
                NextestFilter::binary_id(binary_id).and(names)
            }
        }))
    }

    fn precedence(&self) -> u8 {
        match self {
            NextestFilter::Or(_) => 0,
            NextestFilter::And(_) => 1,
            NextestFilter::Not(_) => 2,
            NextestFilter::Test(_) | NextestFilter::Package(_) | NextestFilter::BinaryId(_) => 3,
        }
    }

    fn fmt_operand(&self, f: &mut fmt::Formatter<'_>, min_precedence: u8) -> fmt::Result {
        if self.precedence() < min_precedence {
            write!(f, "({self})")
        } else {
            write!(f, "{self}")
        }
    }

    fn fmt_operands(
        f: &mut fmt::Formatter<'_>,
        operands: &[NextestFilter],
        operator: &str,
        min_precedence: u8,
    ) -> fmt::Result {
        for (index, operand) in operands.iter().enumerate() {
            if index > 0 {
                f.write_str(operator)?;
            }
            operand.fmt_operand(f, min_precedence)?;
        }
        Ok(())
    }
}

impl ops::Not for NextestFilter {
    type Output = NextestFilter;

    fn not(self) -> NextestFilter {
        NextestFilter::Not(Box::new(self))
    }
}

impl fmt::Display for NextestFilter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NextestFilter::Test(matcher) => write!(f, "test({matcher})"),
            NextestFilter::Package(matcher) => write!(f, "package({matcher})"),
            NextestFilter::BinaryId(matcher) => write!(f, "binary_id({matcher})"),
            NextestFilter::Not(operand) => {
                f.write_str("not ")?;
                operand.fmt_operand(f, 2)
            }
            NextestFilter::And(operands) => NextestFilter::fmt_operands(f, operands, " & ", 2),
            NextestFilter::Or(operands) => NextestFilter::fmt_operands(f, operands, " | ", 1),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(binary_id: &str, test_name: &str) -> NextestTestId {
        NextestTestId {
            binary_id: binary_id.to_owned(),
            test_name: test_name.to_owned(),
        }
    }

    #[test]
    fn renders_predicates_with_explicit_matchers() {
        assert_eq!(
            NextestFilter::test_equal("tests::parses_header").to_string(),
            "test(=tests::parses_header)"
        );
        assert_eq!(
            NextestFilter::test_contains("tests").to_string(),
            "test(~tests)"
        );
        assert_eq!(
            NextestFilter::binary_id("http::bin/server").to_string(),
            "binary_id(=http::bin\\/server)"
        );
        assert_eq!(
            NextestFilter::Test(NameMatcher::Regex("^a/b$".to_owned())).to_string(),
            "test(/^a\\/b$/)"
        );
    }

    #[test]
    fn escapes_special_characters() {
        assert_eq!(
            NextestFilter::test_equal("case(1, \\)").to_string(),
            "test(=case(1\\, \\\\\\))"
        );
    }

    #[test]
    fn parenthesizes_by_precedence() {
        let filter = NextestFilter::test_contains("a")
            .or(NextestFilter::test_contains("b"))
            .and(!NextestFilter::test_equal("c"));
        assert_eq!(filter.to_string(), "(test(~a) | test(~b)) & not test(=c)");
        let filter = NextestFilter::package("p")
            .and(NextestFilter::test_equal("t"))
            .or(NextestFilter::test_equal("u"));
        assert_eq!(filter.to_string(), "package(=p) & test(=t) | test(=u)");
        let filter = !NextestFilter::test_equal("a").or(NextestFilter::test_equal("b"));
        assert_eq!(filter.to_string(), "not (test(=a) | test(=b))");
    }

    #[test]
    fn selects_exactly_the_given_tests() {
        let tests = [
            id("http", "tests::a"),
            id("http::api", "c"),
            id("http", "tests::b"),
            id("http", "tests::a"),
        ];
        assert_eq!(
            NextestFilter::exactly(&tests).unwrap().to_string(),
            "binary_id(=http) & (test(=tests::a) | test(=tests::b)) | binary_id(=http::api) & test(=c)"
        );
        assert_eq!(
            NextestFilter::exactly(&[id("", "tests::a")])
                .unwrap()
                .to_string(),
            "test(=tests::a)"
        );
        assert_eq!(NextestFilter::exactly(&[]), None);
    }
}
