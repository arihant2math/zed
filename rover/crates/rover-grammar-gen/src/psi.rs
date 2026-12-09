//! Computes the child accessors of PSI types, following Grammar-Kit's `RuleGraphHelper`: private
//! rules and meta rule calls are inlined, external calls contribute nothing, references to public
//! rules contribute their PSI type, and children of one `extends` hierarchy collapse into the
//! hierarchy root.

use std::collections::{HashMap, HashSet};

use anyhow::{Result, bail};

use crate::bnf::{AttrValue, Expr, Modifier};
use crate::grammar::Grammar;
use crate::naming::{escape_keyword, kind_name, snake};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cardinality {
    Optional,
    Required,
    AtLeastOne,
    Any,
}

impl Cardinality {
    pub fn is_many(self) -> bool {
        matches!(self, Cardinality::AtLeastOne | Cardinality::Any)
    }

    fn is_optional(self) -> bool {
        matches!(self, Cardinality::Optional | Cardinality::Any)
    }

    fn from_flags(many: bool, optional: bool) -> Cardinality {
        match (many, optional) {
            (false, false) => Cardinality::Required,
            (false, true) => Cardinality::Optional,
            (true, false) => Cardinality::AtLeastOne,
            (true, true) => Cardinality::Any,
        }
    }

    fn optional(self) -> Cardinality {
        Cardinality::from_flags(self.is_many(), true)
    }

    fn many(self) -> Cardinality {
        Cardinality::from_flags(true, self.is_optional())
    }

    /// The same child occurring twice in a sequence.
    fn and(self, other: Cardinality) -> Cardinality {
        Cardinality::from_flags(true, self.is_optional() && other.is_optional())
    }

    /// The same child occurring in two alternatives.
    fn or(self, other: Cardinality) -> Cardinality {
        Cardinality::from_flags(
            self.is_many() || other.is_many(),
            self.is_optional() || other.is_optional(),
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Member {
    /// A child node of the PSI type defined by the rule.
    Node(usize),
    /// A child token of the kind.
    Token(String),
}

type Members = Vec<(Member, Cardinality)>;

fn merge(
    members: &mut Members,
    member: Member,
    cardinality: Cardinality,
    combine: fn(Cardinality, Cardinality) -> Cardinality,
) {
    match members.iter_mut().find(|(existing, _)| *existing == member) {
        Some((_, existing)) => *existing = combine(*existing, cardinality),
        None => members.push((member, cardinality)),
    }
}

struct Collector<'g> {
    grammar: &'g Grammar,
    /// Maps PSI rules to the hierarchy root they collapse into.
    collapse: HashMap<usize, usize>,
    visiting: HashSet<usize>,
}

impl Collector<'_> {
    fn collect(&mut self, expr: &Expr, uppers_only: bool) -> Members {
        match expr {
            Expr::Sequence(children) => {
                let mut members = Members::new();
                for child in children {
                    for (member, cardinality) in self.collect(child, uppers_only) {
                        merge(&mut members, member, cardinality, Cardinality::and);
                    }
                }
                members
            }
            Expr::Choice(children) => {
                let alternatives: Vec<Members> = children
                    .iter()
                    .map(|child| self.collect(child, uppers_only))
                    .collect();
                let mut members = Members::new();
                for alternative in &alternatives {
                    for (member, _) in alternative {
                        if members.iter().any(|(existing, _)| existing == member) {
                            continue;
                        }
                        let mut cardinality = None::<Cardinality>;
                        let mut absent = false;
                        for other in &alternatives {
                            match other.iter().find(|(candidate, _)| candidate == member) {
                                Some(&(_, found)) => {
                                    cardinality = Some(cardinality.map_or(found, |c| c.or(found)));
                                }
                                None => absent = true,
                            }
                        }
                        if let Some(cardinality) = cardinality {
                            let cardinality = if absent {
                                cardinality.optional()
                            } else {
                                cardinality
                            };
                            members.push((member.clone(), cardinality));
                        }
                    }
                }
                members
            }
            Expr::Optional(child) => self.map(child, uppers_only, Cardinality::optional),
            Expr::ZeroOrMore(child) => self.map(child, uppers_only, |cardinality| {
                cardinality.many().optional()
            }),
            Expr::OneOrMore(child) => self.map(child, uppers_only, Cardinality::many),
            Expr::And(_) | Expr::Not(_) => Members::new(),
            Expr::Reference(name) => match self.grammar.rule(name) {
                Some(rule) => self.collect_rule(rule, uppers_only),
                None if uppers_only => Members::new(),
                None => vec![(Member::Token(kind_name(name)), Cardinality::Required)],
            },
            Expr::Literal { text, .. } => match self.grammar.token_for_text(text) {
                Some(token) if !uppers_only => {
                    vec![(Member::Token(kind_name(token)), Cardinality::Required)]
                }
                _ => Members::new(),
            },
            Expr::External { name, args } => {
                let Some(rule) = self.grammar.rule(name) else {
                    return Members::new();
                };
                if !self.grammar.rules[rule].has(Modifier::Meta) || !self.visiting.insert(rule) {
                    return Members::new();
                }
                let params: HashMap<String, Expr> = self
                    .grammar
                    .meta_params(rule)
                    .into_iter()
                    .zip(args.iter().cloned())
                    .collect();
                let body = substitute(&self.grammar.rules[rule].expr, &params);
                let members = self.collect(&body, uppers_only);
                self.visiting.remove(&rule);
                members
            }
        }
    }

    fn map(
        &mut self,
        child: &Expr,
        uppers_only: bool,
        f: fn(Cardinality) -> Cardinality,
    ) -> Members {
        self.collect(child, uppers_only)
            .into_iter()
            .map(|(member, cardinality)| (member, f(cardinality)))
            .collect()
    }

    fn collect_rule(&mut self, rule: usize, uppers_only: bool) -> Members {
        let grammar = self.grammar;
        let rule_ref = &grammar.rules[rule];
        if rule_ref.has(Modifier::External) || rule_ref.has(Modifier::Meta) {
            return Members::new();
        }
        if grammar.is_private(rule) {
            if !self.visiting.insert(rule) {
                return Members::new();
            }
            let members = self.collect(&rule_ref.expr, uppers_only);
            self.visiting.remove(&rule);
            return members;
        }
        if uppers_only && !rule_ref.has(Modifier::Upper) {
            return Members::new();
        }
        let Some(psi) = grammar.psi_rule(rule) else {
            return Members::new();
        };
        if is_upper_placeholder(grammar, psi) {
            // Nodes of a placeholder element type are always replaced by one of the `upper`
            // rules they contain, so those are the actual children.
            if !self.visiting.insert(rule) {
                return Members::new();
            }
            let members = self
                .collect(&rule_ref.expr, true)
                .into_iter()
                .map(|(member, cardinality)| (member, cardinality.optional()))
                .collect();
            self.visiting.remove(&rule);
            return members;
        }
        let target = self.collapse.get(&psi).copied().unwrap_or(psi);
        vec![(Member::Node(target), Cardinality::Required)]
    }
}

/// A fake rule with an empty body used as the element type of rules that are always upped.
fn is_upper_placeholder(grammar: &Grammar, psi: usize) -> bool {
    let rule = &grammar.rules[psi];
    rule.has(Modifier::Fake) && rule.expr == Expr::Sequence(Vec::new())
}

pub(crate) fn substitute(expr: &Expr, params: &HashMap<String, Expr>) -> Expr {
    let boxed = |child: &Expr| Box::new(substitute(child, params));
    match expr {
        Expr::Sequence(children) => Expr::Sequence(
            children
                .iter()
                .map(|child| substitute(child, params))
                .collect(),
        ),
        Expr::Choice(children) => Expr::Choice(
            children
                .iter()
                .map(|child| substitute(child, params))
                .collect(),
        ),
        Expr::Optional(child) => Expr::Optional(boxed(child)),
        Expr::ZeroOrMore(child) => Expr::ZeroOrMore(boxed(child)),
        Expr::OneOrMore(child) => Expr::OneOrMore(boxed(child)),
        Expr::And(child) => Expr::And(boxed(child)),
        Expr::Not(child) => Expr::Not(boxed(child)),
        Expr::External { name, args } if args.is_empty() && params.contains_key(name) => {
            params[name].clone()
        }
        Expr::External { name, args } => Expr::External {
            name: name.clone(),
            args: args.iter().map(|arg| substitute(arg, params)).collect(),
        },
        Expr::Reference(_) | Expr::Literal { .. } => expr.clone(),
    }
}

/// The hierarchy root of the PSI rule `rule` (following `extends`), if it has one.
fn hierarchy_root(grammar: &Grammar, rule: usize) -> Option<usize> {
    let mut current = rule;
    let mut seen = HashSet::new();
    while seen.insert(current) {
        match grammar.info[current]
            .super_rule
            .and_then(|super_rule| grammar.psi_rule(super_rule))
        {
            Some(super_rule) => current = super_rule,
            None => break,
        }
    }
    (current != rule || !grammar.psi_subtypes(rule).is_empty()).then_some(current)
}

/// The children of the PSI rule `rule` with their cardinalities.
pub fn members(grammar: &Grammar, rule: usize) -> Vec<(Member, Cardinality)> {
    let mut collector = Collector {
        grammar,
        collapse: HashMap::new(),
        visiting: HashSet::from([rule]),
    };
    let initial = collector.collect(&grammar.rules[rule].expr, false);
    let mut by_root: HashMap<usize, Vec<usize>> = HashMap::new();
    for (member, _) in &initial {
        if let Member::Node(node) = member
            && let Some(root) = hierarchy_root(grammar, *node)
        {
            by_root.entry(root).or_default().push(*node);
        }
    }
    for (root, nodes) in by_root {
        if nodes.len() > 1 {
            for node in nodes {
                collector.collapse.insert(node, root);
            }
        }
    }
    if collector.collapse.is_empty() {
        return initial;
    }
    collector.collect(&grammar.rules[rule].expr, false)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AccessorKind {
    /// The first child node of the PSI type of the rule.
    Node(usize),
    /// All child nodes of the PSI type of the rule.
    Nodes(usize),
    /// The `n`-th child node of the PSI type of the rule.
    NthNode(usize, usize),
    /// The first child token of the kind.
    Token(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Accessor {
    pub name: String,
    pub kind: AccessorKind,
}

/// The generated accessors of the PSI rule `rule`: child nodes first, then the custom `methods`
/// attribute, then child tokens (`generateTokenAccessors`).
pub fn accessors(grammar: &Grammar, rule: usize) -> Result<Vec<Accessor>> {
    let members = members(grammar, rule);
    let mut accessors: Vec<Accessor> = Vec::new();
    let push = |accessors: &mut Vec<Accessor>, accessor: Accessor| -> Result<()> {
        if accessors
            .iter()
            .any(|existing| existing.name == accessor.name)
        {
            bail!(
                "rule `{}`: two accessors are named `{}`",
                grammar.rules[rule].name,
                accessor.name
            );
        }
        accessors.push(accessor);
        Ok(())
    };
    for (member, cardinality) in &members {
        if let Member::Node(node) = member {
            let base = snake(&grammar.rules[*node].name);
            let accessor = if cardinality.is_many() {
                Accessor {
                    name: format!("{base}_list"),
                    kind: AccessorKind::Nodes(*node),
                }
            } else {
                Accessor {
                    name: escape_keyword(base),
                    kind: AccessorKind::Node(*node),
                }
            };
            push(&mut accessors, accessor)?;
        }
    }
    if let Some(AttrValue::List(entries)) = grammar.rules[rule].attr("methods") {
        for entry in entries {
            let (Some(name), Some(path)) = (&entry.name, entry.value.as_text()) else {
                bail!(
                    "rule `{}`: malformed `methods` entry",
                    grammar.rules[rule].name
                );
            };
            let (target, index) = parse_method_path(path).ok_or_else(|| {
                anyhow::anyhow!(
                    "rule `{}`: unsupported method path {path:?}",
                    grammar.rules[rule].name
                )
            })?;
            let Some(target) = grammar
                .rule(target)
                .and_then(|target| grammar.psi_rule(target))
            else {
                bail!(
                    "rule `{}`: method `{name}` refers to unknown rule",
                    grammar.rules[rule].name
                );
            };
            let kind = match index {
                Some(index) => AccessorKind::NthNode(target, index),
                None => AccessorKind::Node(target),
            };
            push(
                &mut accessors,
                Accessor {
                    name: escape_keyword(snake(name)),
                    kind,
                },
            )?;
        }
    }
    let generate_tokens = matches!(
        grammar.global_attr("generateTokenAccessors"),
        Some(AttrValue::Bool(true))
    );
    if generate_tokens {
        for (member, _) in &members {
            if let Member::Token(kind) = member {
                push(
                    &mut accessors,
                    Accessor {
                        name: escape_keyword(kind.to_ascii_lowercase()),
                        kind: AccessorKind::Token(kind.clone()),
                    },
                )?;
            }
        }
    }
    Ok(accessors)
}

/// Parses Grammar-Kit method paths of the form `/Rule[index]` or `Rule`.
fn parse_method_path(path: &str) -> Option<(&str, Option<usize>)> {
    let path = path.strip_prefix('/').unwrap_or(path);
    match path.split_once('[') {
        Some((name, index)) => {
            let index = index.strip_suffix(']')?.parse().ok()?;
            Some((name, Some(index)))
        }
        None => Some((path, None)),
    }
}
