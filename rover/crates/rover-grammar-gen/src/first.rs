//! FIRST sets of grammar expressions, used to guard parsing functions with a cheap check of
//! the next token the way Grammar-Kit's `BnfFirstNextAnalyzer` (with opaque public rules) and
//! `generateFirstCheck` do.

use std::collections::{BTreeSet, HashMap, HashSet};

use crate::bnf::{Expr, Modifier};
use crate::grammar::Grammar;
use crate::naming::kind_name;
use crate::psi::substitute;

/// The tokens an expression can start with.
#[derive(Debug, Default)]
pub struct FirstSet {
    /// Token kind names.
    pub tokens: BTreeSet<String>,
    /// The expression may match without consuming anything.
    pub empty: bool,
    /// The expression may start with something not known statically: an external utility or a
    /// text matched literal.
    pub any: bool,
}

impl FirstSet {
    fn token(kind: String) -> FirstSet {
        FirstSet {
            tokens: BTreeSet::from([kind]),
            ..FirstSet::default()
        }
    }

    fn any() -> FirstSet {
        FirstSet {
            any: true,
            ..FirstSet::default()
        }
    }

    fn empty() -> FirstSet {
        FirstSet {
            empty: true,
            ..FirstSet::default()
        }
    }

    fn add(&mut self, other: FirstSet) {
        self.tokens.extend(other.tokens);
        self.any |= other.any;
    }

    /// The token kinds checkable before parsing, or `None` if the expression may match
    /// anything else.
    pub fn checkable(&self) -> Option<&BTreeSet<String>> {
        (!self.any && !self.empty && !self.tokens.is_empty()).then_some(&self.tokens)
    }
}

/// The FIRST set of the body of `rule`. With `public_rule_opaque`, references to public rules
/// make the set unknown instead of being looked into.
pub fn rule_first(grammar: &Grammar, rule: usize, public_rule_opaque: bool) -> FirstSet {
    let mut analyzer = Analyzer {
        grammar,
        public_rule_opaque,
        visited: HashSet::from([rule]),
    };
    analyzer.first(&grammar.rules[rule].expr, &HashMap::new())
}

struct Analyzer<'g> {
    grammar: &'g Grammar,
    public_rule_opaque: bool,
    /// Rules already entered; recursive references contribute nothing.
    visited: HashSet<usize>,
}

impl Analyzer<'_> {
    fn first(&mut self, expr: &Expr, params: &HashMap<String, Expr>) -> FirstSet {
        let grammar = self.grammar;
        match expr {
            Expr::Sequence(children) => {
                let mut result = FirstSet::default();
                for child in children {
                    let first = self.first(child, params);
                    let empty = first.empty;
                    result.add(first);
                    if !empty {
                        return result;
                    }
                }
                result.empty = true;
                result
            }
            Expr::Choice(children) => {
                let mut result = FirstSet::default();
                for child in children {
                    let first = self.first(child, params);
                    result.empty |= first.empty;
                    result.add(first);
                }
                result
            }
            Expr::Optional(child) | Expr::ZeroOrMore(child) => {
                let mut result = self.first(child, params);
                result.empty = true;
                result
            }
            Expr::OneOrMore(child) => self.first(child, params),
            // The next token must start the `&` operand, so its FIRST set narrows the
            // sequence it starts.
            Expr::And(child) => self.first(child, params),
            Expr::Not(_) => FirstSet::empty(),
            Expr::Literal { text, .. } => match grammar.token_for_text(text) {
                Some(token) => FirstSet::token(kind_name(token)),
                None => FirstSet::any(),
            },
            Expr::Reference(name) => match grammar.rule(name) {
                None => FirstSet::token(kind_name(name)),
                Some(rule) => self.rule(rule, &HashMap::new()),
            },
            Expr::External { name, args } => {
                if args.is_empty()
                    && let Some(param) = params.get(name)
                {
                    let param = param.clone();
                    return self.first(&param, &HashMap::new());
                }
                let Some(rule) = grammar.rule(name) else {
                    return FirstSet::any();
                };
                if !grammar.rules[rule].has(Modifier::Meta) {
                    return self.rule(rule, &HashMap::new());
                }
                let meta_params: HashMap<String, Expr> = grammar
                    .meta_params(rule)
                    .into_iter()
                    .zip(args.iter().map(|arg| substitute(arg, params)))
                    .collect();
                self.rule(rule, &meta_params)
            }
        }
    }

    fn rule(&mut self, rule: usize, params: &HashMap<String, Expr>) -> FirstSet {
        let rule_ref = &self.grammar.rules[rule];
        if rule_ref.has(Modifier::External)
            || self.public_rule_opaque && !self.grammar.is_private(rule)
        {
            return FirstSet::any();
        }
        if !self.visited.insert(rule) {
            return FirstSet::default();
        }
        let result = self.first(&rule_ref.expr, params);
        self.visited.remove(&rule);
        result
    }
}
