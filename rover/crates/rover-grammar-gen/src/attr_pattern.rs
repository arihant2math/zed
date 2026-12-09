//! A small backtracking matcher for the Java regular expressions used in Grammar-Kit attribute
//! patterns (`extends("(.+Expr|StructLiteral)")`, `pin = 'identifier'`). Unlike the `regex`
//! crate it supports negative lookahead, which `RustParser.bnf` relies on.

use anyhow::{Context as _, Result, bail};

#[derive(Debug, Clone)]
enum Node {
    Char(char),
    Any,
    Class {
        ranges: Vec<(char, char)>,
        negated: bool,
    },
    Sequence(Vec<Node>),
    Alternation(Vec<Node>),
    Repeat {
        node: Box<Node>,
        min: usize,
        max: Option<usize>,
    },
    NegativeLookahead(Box<Node>),
    PositiveLookahead(Box<Node>),
}

#[derive(Debug, Clone)]
pub struct AttrPattern {
    root: Node,
}

impl AttrPattern {
    pub fn new(source: &str) -> Result<AttrPattern> {
        let chars: Vec<char> = source.chars().collect();
        let mut parser = PatternParser {
            chars: &chars,
            position: 0,
        };
        let root = parser
            .alternation()
            .with_context(|| format!("invalid pattern {source:?}"))?;
        if parser.position != chars.len() {
            bail!("invalid pattern {source:?}: unbalanced ')'");
        }
        Ok(AttrPattern { root })
    }

    /// Whether the whole of `text` matches, Java's `Matcher.matches()`.
    pub fn matches(&self, text: &str) -> bool {
        let chars: Vec<char> = text.chars().collect();
        match_node(&self.root, &chars, 0, &mut |end| end == chars.len())
    }
}

struct PatternParser<'a> {
    chars: &'a [char],
    position: usize,
}

impl PatternParser<'_> {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.position).copied()
    }

    fn next(&mut self) -> Option<char> {
        let char = self.peek()?;
        self.position += 1;
        Some(char)
    }

    fn eat(&mut self, char: char) -> bool {
        if self.peek() == Some(char) {
            self.position += 1;
            return true;
        }
        false
    }

    fn alternation(&mut self) -> Result<Node> {
        let mut alternatives = vec![self.sequence()?];
        while self.eat('|') {
            alternatives.push(self.sequence()?);
        }
        Ok(if alternatives.len() == 1 {
            alternatives.remove(0)
        } else {
            Node::Alternation(alternatives)
        })
    }

    fn sequence(&mut self) -> Result<Node> {
        let mut nodes = Vec::new();
        while let Some(char) = self.peek() {
            if char == '|' || char == ')' {
                break;
            }
            let atom = self.atom()?;
            nodes.push(self.quantifier(atom)?);
        }
        Ok(Node::Sequence(nodes))
    }

    fn quantifier(&mut self, node: Node) -> Result<Node> {
        let (min, max) = match self.peek() {
            Some('*') => (0, None),
            Some('+') => (1, None),
            Some('?') => (0, Some(1)),
            _ => return Ok(node),
        };
        self.position += 1;
        if matches!(self.peek(), Some('?' | '+')) {
            bail!("lazy and possessive quantifiers are not supported");
        }
        Ok(Node::Repeat {
            node: Box::new(node),
            min,
            max,
        })
    }

    fn atom(&mut self) -> Result<Node> {
        let Some(char) = self.next() else {
            bail!("unexpected end of pattern");
        };
        Ok(match char {
            '.' => Node::Any,
            '(' => {
                let node = if self.eat('?') {
                    match self.next() {
                        Some('!') => Node::NegativeLookahead(Box::new(self.alternation()?)),
                        Some('=') => Node::PositiveLookahead(Box::new(self.alternation()?)),
                        Some(':') => self.alternation()?,
                        _ => bail!("unsupported group construct"),
                    }
                } else {
                    self.alternation()?
                };
                if !self.eat(')') {
                    bail!("missing ')'");
                }
                node
            }
            '[' => self.class()?,
            '\\' => Node::Char(self.escaped()?),
            '*' | '+' | '?' => bail!("dangling quantifier '{char}'"),
            char => Node::Char(char),
        })
    }

    fn escaped(&mut self) -> Result<char> {
        match self.next() {
            Some('n') => Ok('\n'),
            Some('t') => Ok('\t'),
            Some(char) if !char.is_ascii_alphanumeric() => Ok(char),
            Some(char) => bail!("unsupported escape '\\{char}'"),
            None => bail!("dangling '\\'"),
        }
    }

    fn class(&mut self) -> Result<Node> {
        let negated = self.eat('^');
        let mut ranges = Vec::new();
        loop {
            let start = match self.next() {
                Some(']') if !ranges.is_empty() => break,
                Some('\\') => self.escaped()?,
                Some(char) => char,
                None => bail!("missing ']'"),
            };
            if self.peek() == Some('-') && self.chars.get(self.position + 1) != Some(&']') {
                self.position += 1;
                let end = match self.next() {
                    Some('\\') => self.escaped()?,
                    Some(char) => char,
                    None => bail!("missing ']'"),
                };
                ranges.push((start, end));
            } else {
                ranges.push((start, start));
            }
        }
        Ok(Node::Class { ranges, negated })
    }
}

/// Matches `node` at `position` and calls `rest` with every possible end position until it
/// accepts one.
fn match_node(
    node: &Node,
    text: &[char],
    position: usize,
    rest: &mut dyn FnMut(usize) -> bool,
) -> bool {
    match node {
        Node::Char(expected) => text.get(position) == Some(expected) && rest(position + 1),
        Node::Any => text.get(position).is_some_and(|&char| char != '\n') && rest(position + 1),
        Node::Class { ranges, negated } => {
            text.get(position).is_some_and(|&char| {
                ranges
                    .iter()
                    .any(|&(start, end)| start <= char && char <= end)
                    != *negated
            }) && rest(position + 1)
        }
        Node::Sequence(nodes) => match_sequence(nodes, text, position, rest),
        Node::Alternation(alternatives) => alternatives
            .iter()
            .any(|alternative| match_node(alternative, text, position, rest)),
        Node::Repeat { node, min, max } => match_repeat(node, *min, *max, text, position, rest),
        Node::NegativeLookahead(node) => {
            !match_node(node, text, position, &mut |_| true) && rest(position)
        }
        Node::PositiveLookahead(node) => {
            match_node(node, text, position, &mut |_| true) && rest(position)
        }
    }
}

fn match_sequence(
    nodes: &[Node],
    text: &[char],
    position: usize,
    rest: &mut dyn FnMut(usize) -> bool,
) -> bool {
    match nodes.split_first() {
        None => rest(position),
        Some((first, tail)) => match_node(first, text, position, &mut |next| {
            match_sequence(tail, text, next, rest)
        }),
    }
}

/// Greedy repetition with backtracking.
fn match_repeat(
    node: &Node,
    min: usize,
    max: Option<usize>,
    text: &[char],
    position: usize,
    rest: &mut dyn FnMut(usize) -> bool,
) -> bool {
    if max != Some(0) {
        let matched_more = match_node(node, text, position, &mut |next| {
            // An iteration that consumes nothing would repeat forever.
            next != position
                && match_repeat(
                    node,
                    min.saturating_sub(1),
                    max.map(|max| max - 1),
                    text,
                    next,
                    rest,
                )
        });
        if matched_more {
            return true;
        }
    }
    min == 0 && rest(position)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matches(pattern: &str, text: &str) -> bool {
        AttrPattern::new(pattern).unwrap().matches(text)
    }

    #[test]
    fn grammar_patterns() {
        assert!(matches("(.+Expr|StructLiteral)", "AnyExpr"));
        assert!(matches("(.+Expr|StructLiteral)", "StructLiteral"));
        assert!(!matches("(.+Expr|StructLiteral)", "Expr"));
        assert!(!matches("(.+Expr|StructLiteral)", "ExprStmt"));
        assert!(matches(".*CodeFragmentElement", "ReplCodeFragmentElement"));
        assert!(matches(
            "(Fn|Lambda|Path|FnType)Parameters",
            "FnTypeParameters"
        ));
        assert!(!matches(
            "(Fn|Lambda|Path|FnType)Parameters",
            "AnonParameters"
        ));
        assert!(matches(
            "(Pat(Wild|Ref|Tup|Slice|Macro|Struct|TupleStruct|Ident|Range|Box|Const|Rest))|(OrPat)",
            "PatTupleStruct"
        ));
        assert!(matches("identifier", "identifier"));
        assert!(!matches("identifier", "identifiers"));
    }

    #[test]
    fn negative_lookahead() {
        let pattern = "((?!.*_with_recover).*_recover)|(.*_first)|(.*Expr)";
        assert!(matches(pattern, "Item_recover"));
        assert!(!matches(pattern, "Item_with_recover"));
        assert!(matches(pattern, "Pat_first"));
        assert!(matches(pattern, "LitExpr"));
        assert!(!matches(pattern, "Item"));
    }

    #[test]
    fn classes_and_quantifiers() {
        assert!(matches("[a-c]+x?", "abca"));
        assert!(matches("[a-c]+x?", "abx"));
        assert!(!matches("[^a]*", "ba"));
        assert!(matches("a\\.b", "a.b"));
        assert!(!matches("a\\.b", "axb"));
        assert!(AttrPattern::new("(a").is_err());
    }
}
