//! The semantic model of a Grammar-Kit grammar: attribute resolution, tokens, element types,
//! `extends` hierarchies, stubs and expression (Pratt) parsing information.

use std::collections::{HashMap, HashSet};

use anyhow::{Context as _, Result, bail};
use regex::Regex;

use crate::attr_pattern::AttrPattern;
use crate::bnf::{AttrValue, BnfFile, Expr, Modifier, Rule};
use crate::naming::{kind_name, simple_class_name};

/// Whitespace and error tokens of IntelliJ's `TokenType`.
const PLATFORM_TOKENS: &[(&str, &str)] = &[
    ("WHITE_SPACE", "WHITE_SPACE"),
    ("BAD_CHARACTER", "BAD_CHARACTER"),
];

/// Comment tokens declared by `RustParserDefinition`.
const COMMENT_TOKENS: &[&str] = &[
    "BLOCK_COMMENT",
    "EOL_COMMENT",
    "INNER_BLOCK_DOC_COMMENT",
    "OUTER_BLOCK_DOC_COMMENT",
    "INNER_EOL_DOC_COMMENT",
    "OUTER_EOL_DOC_COMMENT",
];

/// Token and composite element types of the doc comment tree declared by `RsDocElementTypes`.
const DOC_KINDS: &[&str] = &[
    "DOC_DATA",
    "DOC_GAP",
    "DOC_ATX_HEADING",
    "DOC_SETEXT_HEADING",
    "DOC_EMPHASIS",
    "DOC_STRONG",
    "DOC_CODE_SPAN",
    "DOC_AUTO_LINK",
    "DOC_INLINE_LINK",
    "DOC_SHORT_REFERENCE_LINK",
    "DOC_FULL_REFERENCE_LINK",
    "DOC_LINK_DEFINITION",
    "DOC_LINK_TEXT",
    "DOC_LINK_LABEL",
    "DOC_LINK_TITLE",
    "DOC_LINK_DESTINATION",
    "DOC_CODE_FENCE",
    "DOC_CODE_BLOCK",
    "DOC_HTML_BLOCK",
    "DOC_CODE_FENCE_START_END",
    "DOC_CODE_FENCE_LANG",
];

const STUB_FACTORY: &str = "org.rust.lang.core.stubs.StubImplementationsKt.factory";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KindClass {
    /// `ERROR`, `EOF`, `DUMMY_BLOCK`.
    Special,
    Token,
    Composite,
}

#[derive(Debug, Clone)]
pub struct Kind {
    pub name: String,
    pub class: KindClass,
    /// The debug name used in parser error messages (IntelliJ's `IElementType.toString()`).
    pub debug_name: String,
    pub is_keyword: bool,
    pub is_trivia: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConsumeType {
    Default,
    Fast,
    Smart,
}

impl ConsumeType {
    pub fn suffix(self) -> &'static str {
        match self {
            ConsumeType::Default => "",
            ConsumeType::Fast => "_fast",
            ConsumeType::Smart => "_smart",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OperatorType {
    Atom,
    Prefix,
    Postfix,
    Binary,
    NAry,
}

#[derive(Debug, Clone)]
pub struct Operator {
    pub rule: usize,
    pub kind: OperatorType,
    pub priority: usize,
    pub operator: Option<Expr>,
    pub tail: Option<Expr>,
    pub right_associative: bool,
}

/// A rule parsed with Grammar-Kit's compact expression parsing (a Pratt parser).
#[derive(Debug, Clone)]
pub struct ExpressionInfo {
    pub root: usize,
    /// Operators in priority order.
    pub operators: Vec<Operator>,
    pub priority_count: usize,
    /// Private rules grouping operators of the same priority.
    pub groups: Vec<usize>,
}

impl ExpressionInfo {
    pub fn operator(&self, rule: usize) -> Option<&Operator> {
        self.operators.iter().find(|operator| operator.rule == rule)
    }
}

#[derive(Debug, Clone, Default)]
pub struct RuleInfo {
    /// The element type the rule produces, `None` for private, meta and external rules.
    pub kind: Option<String>,
    /// Whether the rule defines the PSI type of its element type (rather than being a synonym
    /// via `elementType`).
    pub defines_psi: bool,
    /// The rule named by an `extends` attribute.
    pub super_rule: Option<usize>,
    pub consume: Option<ConsumeType>,
    pub extra_root: bool,
}

#[derive(Debug, Clone)]
pub struct StubKind {
    pub kind: String,
    pub rule: usize,
    pub stub_class: Option<String>,
    pub has_stub_factory: bool,
}

#[derive(Debug)]
pub struct Grammar {
    pub rules: Vec<Rule>,
    global_attrs: Vec<(Option<AttrPattern>, String, AttrValue)>,
    rule_index: HashMap<String, usize>,
    /// The BNF `tokens` attribute: name and value.
    pub token_defs: Vec<(String, String)>,
    token_by_text: HashMap<String, String>,
    pub info: Vec<RuleInfo>,
    pub kinds: Vec<Kind>,
    pub expression: Option<ExpressionInfo>,
    pub stub_kinds: Vec<StubKind>,
    /// The enum named by the `parserImports` static star import, used for bare constants.
    pub static_import_enum: Option<String>,
}

impl Grammar {
    /// Builds the model of `file`, taking the lexer tokens from the JFlex specification
    /// `lexer_spec`.
    pub fn new(file: BnfFile, lexer_spec: &str) -> Result<Grammar> {
        let mut global_attrs = Vec::new();
        for attr in &file.attrs {
            let pattern = attr.pattern.as_deref().map(AttrPattern::new).transpose()?;
            global_attrs.push((pattern, attr.name.clone(), attr.value.clone()));
        }
        let mut rule_index = HashMap::new();
        for (index, rule) in file.rules.iter().enumerate() {
            if rule_index.insert(rule.name.clone(), index).is_some() {
                bail!("line {}: duplicate rule `{}`", rule.line, rule.name);
            }
        }
        if file.rules.is_empty() {
            bail!("the grammar has no rules");
        }
        let mut grammar = Grammar {
            rules: file.rules,
            global_attrs,
            rule_index,
            token_defs: Vec::new(),
            token_by_text: HashMap::new(),
            info: Vec::new(),
            kinds: Vec::new(),
            expression: None,
            stub_kinds: Vec::new(),
            static_import_enum: None,
        };
        grammar.collect_tokens()?;
        grammar.collect_parser_imports()?;
        grammar.validate_references()?;
        grammar.compute_rule_info()?;
        grammar.compute_kinds(lexer_spec)?;
        grammar.compute_expression()?;
        grammar.compute_stubs();
        Ok(grammar)
    }

    pub fn rule(&self, name: &str) -> Option<usize> {
        self.rule_index.get(name).copied()
    }

    /// The grammar root (the first rule), which is always private.
    pub fn root(&self) -> usize {
        0
    }

    pub fn is_private(&self, rule: usize) -> bool {
        let rule_ref = &self.rules[rule];
        rule == self.root()
            || rule_ref.has(Modifier::Private)
            || rule_ref.has(Modifier::Meta)
            || rule_ref.has(Modifier::External)
    }

    /// Resolves attribute `name` for `rule` the way Grammar-Kit does: the rule's own attribute,
    /// then a matching global pattern attribute, then the global default.
    pub fn attr(&self, rule: usize, name: &str) -> Option<&AttrValue> {
        if let Some(value) = self.rules[rule].attr(name) {
            return Some(value);
        }
        let rule_name = &self.rules[rule].name;
        self.global_attrs
            .iter()
            .find(|(pattern, attr_name, _)| {
                attr_name == name
                    && pattern
                        .as_ref()
                        .is_some_and(|pattern| pattern.matches(rule_name))
            })
            .or_else(|| {
                self.global_attrs
                    .iter()
                    .find(|(pattern, attr_name, _)| attr_name == name && pattern.is_none())
            })
            .map(|(_, _, value)| value)
    }

    pub fn global_attr(&self, name: &str) -> Option<&AttrValue> {
        self.global_attrs
            .iter()
            .find(|(pattern, attr_name, _)| attr_name == name && pattern.is_none())
            .map(|(_, _, value)| value)
    }

    /// The `pin` attribute of the parsing function `func_name` of `rule`.
    pub fn pin(&self, rule: usize, func_name: &str) -> Result<Option<&AttrValue>> {
        for attr in &self.rules[rule].attrs {
            if attr.name != "pin" {
                continue;
            }
            let applies = match &attr.pattern {
                None => func_name == self.rules[rule].name,
                Some(pattern) => AttrPattern::new(pattern)?.matches(func_name),
            };
            if applies {
                return Ok(Some(&attr.value));
            }
        }
        Ok(None)
    }

    pub fn is_token(&self, name: &str) -> bool {
        self.rule(name).is_none()
    }

    /// The token named by a string literal, if the literal spells a declared token.
    pub fn token_for_text(&self, text: &str) -> Option<&str> {
        self.token_by_text.get(text).map(String::as_str)
    }

    fn collect_tokens(&mut self) -> Result<()> {
        let Some(AttrValue::List(entries)) = self.global_attr("tokens").cloned() else {
            return Ok(());
        };
        for entry in entries {
            let (Some(name), Some(value)) = (entry.name, entry.value.as_text()) else {
                bail!("malformed `tokens` entry");
            };
            if !self.token_defs.iter().any(|(defined, _)| *defined == name) {
                self.token_defs.push((name.clone(), value.to_owned()));
            }
            self.token_by_text.entry(value.to_owned()).or_insert(name);
        }
        Ok(())
    }

    fn collect_parser_imports(&mut self) -> Result<()> {
        let imports: Vec<String> = self
            .global_attr("parserImports")
            .map(|value| {
                value
                    .as_text_list()
                    .into_iter()
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        for import in imports {
            if let Some(path) = import.strip_prefix("static ")
                && let Some(class) = path.strip_suffix(".*")
            {
                if self.static_import_enum.is_some() {
                    bail!("only one static star import of constants is supported");
                }
                self.static_import_enum = Some(simple_class_name(class).to_owned());
            }
        }
        Ok(())
    }

    /// Meta rule parameters: argument-less externals inside a meta rule naming no rule.
    pub fn meta_params(&self, rule: usize) -> Vec<String> {
        let mut params = Vec::new();
        if !self.rules[rule].has(Modifier::Meta) {
            return params;
        }
        self.rules[rule].expr.walk(&mut |expr| {
            if let Expr::External { name, args } = expr
                && args.is_empty()
                && self.rule(name).is_none()
                && !params.contains(name)
            {
                params.push(name.clone());
            }
        });
        params
    }

    fn validate_references(&self) -> Result<()> {
        for (index, rule) in self.rules.iter().enumerate() {
            let params = self.meta_params(index);
            let mut error = None;
            rule.expr.walk(&mut |expr| {
                if let Expr::External { name, args } = expr
                    && let Some(target) = self.rule(name)
                {
                    let target_rule = &self.rules[target];
                    if target_rule.has(Modifier::Meta) {
                        let expected = self.meta_params(target).len();
                        if args.len() != expected {
                            error.get_or_insert(format!(
                                "`{name}` expects {expected} arguments, got {}",
                                args.len()
                            ));
                        }
                    } else if !args.is_empty() {
                        error.get_or_insert(format!("`{name}` is not a meta rule"));
                    }
                }
                if let Expr::Reference(name) = expr
                    && params.contains(name)
                {
                    error.get_or_insert(format!(
                        "meta parameter `{name}` must be used as <<{name}>>"
                    ));
                }
            });
            if let Some(error) = error {
                bail!("line {}: rule `{}`: {error}", rule.line, rule.name);
            }
        }
        Ok(())
    }

    fn compute_rule_info(&mut self) -> Result<()> {
        let mut info = vec![RuleInfo::default(); self.rules.len()];
        for index in 0..self.rules.len() {
            if self.is_private(index) {
                continue;
            }
            let kind_target = self.element_type_target(index)?;
            info[index].kind = Some(kind_name(&kind_target));
            info[index].defines_psi = kind_target == self.rules[index].name;
            info[index].super_rule = self
                .attr(index, "extends")
                .and_then(AttrValue::as_text)
                .and_then(|name| self.rule(name))
                .filter(|&target| target != index);
            info[index].extra_root =
                matches!(self.attr(index, "extraRoot"), Some(AttrValue::Bool(true)));
        }
        for (index, info) in info.iter_mut().enumerate() {
            info.consume = match self
                .attr(index, "consumeTokenMethod")
                .and_then(AttrValue::as_text)
            {
                None => None,
                Some("consumeToken") => Some(ConsumeType::Default),
                Some("consumeTokenFast") => Some(ConsumeType::Fast),
                Some("consumeTokenSmart") => Some(ConsumeType::Smart),
                Some(method) => bail!(
                    "rule `{}`: unknown consumeTokenMethod `{method}`",
                    self.rules[index].name
                ),
            };
        }
        self.info = info;
        Ok(())
    }

    /// The name whose element type `rule` produces, following `elementType` redirections.
    fn element_type_target(&self, rule: usize) -> Result<String> {
        let mut current = rule;
        let mut visited = HashSet::new();
        loop {
            if !visited.insert(current) {
                bail!("rule `{}`: cyclic elementType", self.rules[rule].name);
            }
            let Some(target) = self
                .attr(current, "elementType")
                .and_then(AttrValue::as_text)
            else {
                return Ok(self.rules[current].name.clone());
            };
            match self.rule(target) {
                Some(target_rule) if target_rule != current => current = target_rule,
                Some(_) => return Ok(self.rules[current].name.clone()),
                None => return Ok(target.to_owned()),
            }
        }
    }

    pub fn consume_type(&self, rule: usize) -> ConsumeType {
        self.info[rule].consume.unwrap_or(ConsumeType::Default)
    }

    /// The rule that defines the PSI of `rule`'s element type.
    pub fn psi_rule(&self, rule: usize) -> Option<usize> {
        let kind = self.info[rule].kind.as_ref()?;
        (0..self.rules.len()).find(|&index| {
            self.info[index].defines_psi && self.info[index].kind.as_ref() == Some(kind)
        })
    }

    /// Direct PSI subtypes of the PSI rule `rule` (rules extending it that define their own PSI).
    pub fn psi_subtypes(&self, rule: usize) -> Vec<usize> {
        (0..self.rules.len())
            .filter(|&index| {
                self.info[index].defines_psi
                    && self.info[index]
                        .super_rule
                        .and_then(|super_rule| self.psi_rule(super_rule))
                        == Some(rule)
            })
            .collect()
    }

    /// All element types extending the element type of the PSI rule `rule`, transitively,
    /// including its own.
    pub fn extends_set(&self, rule: usize) -> Vec<String> {
        let mut kinds: Vec<String> = self.info[rule].kind.iter().cloned().collect();
        let mut stack = vec![rule];
        let mut visited = HashSet::new();
        while let Some(current) = stack.pop() {
            if !visited.insert(current) {
                continue;
            }
            for index in 0..self.rules.len() {
                let Some(super_rule) = self.info[index].super_rule else {
                    continue;
                };
                if self.psi_rule(super_rule) != Some(current) {
                    continue;
                }
                if let Some(kind) = &self.info[index].kind
                    && !kinds.contains(kind)
                {
                    kinds.push(kind.clone());
                }
                if let Some(psi) = self.psi_rule(index) {
                    stack.push(psi);
                }
            }
        }
        kinds
    }

    /// PSI rules whose element types are extended by others, Grammar-Kit's `EXTENDS_SETS_`.
    pub fn hierarchy_roots(&self) -> Vec<usize> {
        (0..self.rules.len())
            .filter(|&index| self.info[index].defines_psi && self.extends_set(index).len() > 1)
            .filter(|&index| {
                self.info[index]
                    .super_rule
                    .and_then(|super_rule| self.psi_rule(super_rule))
                    .is_none()
            })
            .collect()
    }

    /// Whether markers of `rule` may collapse into a child of a subtype element type.
    /// Rules calling an external utility may also collapse, as the element type such a call
    /// produces is unknown (Grammar-Kit's external PSI in `RuleGraphHelper.canCollapse`).
    pub fn collapsible(&self, rule: usize) -> bool {
        self.psi_rule(rule)
            .is_some_and(|psi| self.extends_set(psi).len() > 1)
            || self.calls_external(&self.rules[rule].expr, &[], &mut HashSet::from([rule]))
    }

    /// Whether `expr` calls an external utility outside of predicates, looking through private
    /// and meta rules. `params` are the meta parameters of the enclosing meta rule.
    fn calls_external(&self, expr: &Expr, params: &[String], visited: &mut HashSet<usize>) -> bool {
        match expr {
            Expr::Sequence(children) | Expr::Choice(children) => children
                .iter()
                .any(|child| self.calls_external(child, params, visited)),
            Expr::Optional(child) | Expr::ZeroOrMore(child) | Expr::OneOrMore(child) => {
                self.calls_external(child, params, visited)
            }
            Expr::And(_) | Expr::Not(_) | Expr::Literal { .. } => false,
            Expr::Reference(name) => match self.rule(name) {
                Some(target) if self.rules[target].has(Modifier::External) => true,
                Some(target) if self.is_private(target) && visited.insert(target) => {
                    self.calls_external(&self.rules[target].expr, &[], visited)
                }
                _ => false,
            },
            Expr::External { name, args } => {
                if args.is_empty() && params.contains(name) {
                    return false;
                }
                match self.rule(name) {
                    Some(target) if self.rules[target].has(Modifier::Meta) => {
                        let meta_params = self.meta_params(target);
                        args.iter()
                            .any(|arg| self.calls_external(arg, params, visited))
                            || visited.insert(target)
                                && self.calls_external(
                                    &self.rules[target].expr,
                                    &meta_params,
                                    visited,
                                )
                    }
                    Some(target) => self.calls_external(
                        &Expr::Reference(self.rules[target].name.clone()),
                        params,
                        visited,
                    ),
                    None => true,
                }
            }
        }
    }

    fn compute_kinds(&mut self, lexer_spec: &str) -> Result<()> {
        let mut kinds: Vec<Kind> = Vec::new();
        let push = |kinds: &mut Vec<Kind>, name: String, class: KindClass, debug_name: String| {
            if let Some(existing) = kinds.iter().find(|kind| kind.name == name) {
                if existing.class != class {
                    bail!("`{name}` is both a token and a composite element type");
                }
                return Ok(());
            }
            kinds.push(Kind {
                name,
                class,
                debug_name,
                is_keyword: false,
                is_trivia: false,
            });
            Ok(())
        };
        for name in ["ERROR", "EOF", "DUMMY_BLOCK"] {
            push(
                &mut kinds,
                name.to_owned(),
                KindClass::Special,
                name.to_owned(),
            )?;
        }
        for (name, debug_name) in PLATFORM_TOKENS {
            push(
                &mut kinds,
                (*name).to_owned(),
                KindClass::Token,
                (*debug_name).to_owned(),
            )?;
        }
        for name in COMMENT_TOKENS {
            push(
                &mut kinds,
                (*name).to_owned(),
                KindClass::Token,
                format!("<{name}>"),
            )?;
        }
        for (name, value) in &self.token_defs {
            push(&mut kinds, kind_name(name), KindClass::Token, value.clone())?;
        }
        let mut referenced = Vec::new();
        for rule in &self.rules {
            rule.expr.walk(&mut |expr| {
                if let Expr::Reference(name) = expr
                    && self.rule(name).is_none()
                {
                    referenced.push(name.clone());
                }
            });
        }
        for name in referenced {
            push(&mut kinds, kind_name(&name), KindClass::Token, name)?;
        }
        let lexer = lexer_tokens(lexer_spec)?;
        for name in &lexer.tokens {
            push(&mut kinds, name.clone(), KindClass::Token, name.clone())?;
        }
        for name in DOC_KINDS {
            let class = if matches!(*name, "DOC_DATA" | "DOC_GAP") {
                KindClass::Token
            } else {
                KindClass::Composite
            };
            push(&mut kinds, (*name).to_owned(), class, format!("<{name}>"))?;
        }
        let root_kind = kind_name(&self.rules[self.root()].name);
        push(
            &mut kinds,
            root_kind.clone(),
            KindClass::Composite,
            root_kind,
        )?;
        for info in &self.info {
            if let Some(kind) = &info.kind {
                push(&mut kinds, kind.clone(), KindClass::Composite, kind.clone())?;
            }
        }
        let contextual_keywords: Vec<String> = self
            .token_defs
            .iter()
            .filter(|(_, value)| {
                value.strip_suffix("_kw").is_some_and(|word| {
                    !word.is_empty() && word.chars().all(|c| c.is_ascii_lowercase())
                })
            })
            .map(|(name, _)| kind_name(name))
            .collect();
        for kind in &mut kinds {
            kind.is_keyword =
                lexer.keywords.contains(&kind.name) || contextual_keywords.contains(&kind.name);
            kind.is_trivia =
                kind.name == "WHITE_SPACE" || COMMENT_TOKENS.contains(&kind.name.as_str());
        }
        if kinds.len() > 512 {
            bail!("{} syntax kinds do not fit into a TokenSet", kinds.len());
        }
        self.kinds = kinds;
        Ok(())
    }

    fn compute_expression(&mut self) -> Result<()> {
        for index in 0..self.rules.len() {
            if let Some(info) = self.expression_info(index)? {
                if self.expression.is_some() {
                    bail!("only one expression root is supported");
                }
                self.expression = Some(info);
            }
        }
        Ok(())
    }

    /// Detects whether `rule` is the root of a compact expression grammar: a public rule whose
    /// body is a choice of rules extending it (directly or through private priority groups),
    /// some of which use the root as an operand.
    fn expression_info(&self, rule: usize) -> Result<Option<ExpressionInfo>> {
        if self.is_private(rule) || !self.info[rule].defines_psi {
            return Ok(None);
        }
        let Expr::Choice(alternatives) = &self.rules[rule].expr else {
            return Ok(None);
        };
        let mut groups: Vec<Vec<usize>> = Vec::new();
        let mut group_rules = Vec::new();
        for alternative in alternatives {
            let Some(member) = self.leading_rule(alternative) else {
                return Ok(None);
            };
            if self.is_private(member) {
                let Expr::Choice(members) = &self.rules[member].expr else {
                    return Ok(None);
                };
                let mut group = Vec::new();
                for member in members {
                    let Some(member) = self.leading_rule(member) else {
                        return Ok(None);
                    };
                    group.push(member);
                }
                groups.push(group);
                group_rules.push(member);
            } else {
                groups.push(vec![member]);
            }
        }
        let extends_root = |member: usize| {
            self.info[member]
                .super_rule
                .and_then(|super_rule| self.psi_rule(super_rule))
                == Some(rule)
        };
        if !groups.iter().flatten().all(|&member| extends_root(member)) {
            return Ok(None);
        }
        let root_name = &self.rules[rule].name;
        let mut operators = Vec::new();
        for (priority, group) in groups.iter().enumerate() {
            for &member in group {
                operators.push(self.classify_operator(member, root_name, priority)?);
            }
        }
        if operators
            .iter()
            .all(|operator| operator.kind == OperatorType::Atom)
        {
            return Ok(None);
        }
        Ok(Some(ExpressionInfo {
            root: rule,
            operators,
            priority_count: groups.len(),
            groups: group_rules,
        }))
    }

    /// The rule an alternative of an expression root stands for. Trailing predicates, like in
    /// `PathExpr !'('`, do not change the operator.
    fn leading_rule(&self, expr: &Expr) -> Option<usize> {
        match expr {
            Expr::Reference(name) => self.rule(name),
            Expr::Sequence(children) => match children.first()? {
                Expr::Reference(name) => self.rule(name),
                _ => None,
            },
            _ => None,
        }
    }

    fn classify_operator(&self, rule: usize, root_name: &str, priority: usize) -> Result<Operator> {
        let is_root = |expr: &Expr| matches!(expr, Expr::Reference(name) if name == root_name);
        // A synonym of the root (a rule with `elementType` set to the root) ending a rule is
        // its operand as well, like in `LetExpr ::= LetExprStart NoStructLitExpr`.
        let is_synonym = |expr: &Expr| match expr {
            Expr::Reference(name) => self.rule(name).is_some_and(|target| {
                self.rules[target]
                    .attr("elementType")
                    .and_then(AttrValue::as_text)
                    == Some(root_name)
            }),
            _ => false,
        };
        let children: Vec<Expr> = match &self.rules[rule].expr {
            Expr::Sequence(children) => children.clone(),
            expr => vec![expr.clone()],
        };
        let combine = |slice: &[Expr]| -> Option<Expr> {
            match slice {
                [] => None,
                [single] => Some(single.clone()),
                many => Some(Expr::Sequence(many.to_vec())),
            }
        };
        let right_associative = matches!(
            self.attr(rule, "rightAssociative"),
            Some(AttrValue::Bool(true))
        );
        let mut operator = Operator {
            rule,
            kind: OperatorType::Atom,
            priority,
            operator: None,
            tail: None,
            right_associative,
        };
        let last_operand = children
            .iter()
            .enumerate()
            .skip(1)
            .rev()
            .find(|&(index, child)| {
                is_root(child) || index == children.len() - 1 && is_synonym(child)
            })
            .map(|(index, _)| index);
        if children.len() > 1 && is_root(&children[0]) {
            let n_ary_tail = children.last().and_then(|last| match last {
                Expr::OneOrMore(inner) => match inner.as_ref() {
                    Expr::Sequence(items)
                        if items.len() > 1 && items.last().is_some_and(is_root) =>
                    {
                        Some(items[..items.len() - 1].to_vec())
                    }
                    _ => None,
                },
                _ => None,
            });
            if let Some(index) = last_operand.filter(|&index| index > 1) {
                operator.kind = OperatorType::Binary;
                operator.operator = combine(&children[1..index]);
                operator.tail = combine(&children[index + 1..]);
            } else if let (Some(operator_items), 2) = (n_ary_tail, children.len()) {
                operator.kind = OperatorType::NAry;
                operator.operator = combine(&operator_items);
            } else {
                operator.kind = OperatorType::Postfix;
                operator.operator = combine(&children[1..]);
            }
        } else if let Some(index) = last_operand {
            operator.kind = OperatorType::Prefix;
            operator.operator = combine(&children[..index]);
            operator.tail = combine(&children[index + 1..]);
        } else if is_root(&children[0]) && children.len() == 1 {
            bail!(
                "rule `{}` is an alias of the expression root",
                self.rules[rule].name
            );
        }
        Ok(operator)
    }

    fn compute_stubs(&mut self) {
        for index in 0..self.rules.len() {
            if !self.info[index].defines_psi {
                continue;
            }
            let Some(kind) = self.info[index].kind.clone() else {
                continue;
            };
            let stub_class = self.rules[index]
                .attr("stubClass")
                .and_then(AttrValue::as_text)
                .map(|class| simple_class_name(class).to_owned());
            let has_stub_factory = self.rules[index]
                .attr("elementTypeFactory")
                .and_then(AttrValue::as_text)
                == Some(STUB_FACTORY);
            if stub_class.is_some() || has_stub_factory {
                self.stub_kinds.push(StubKind {
                    kind,
                    rule: index,
                    stub_class,
                    has_stub_factory,
                });
            }
        }
    }

    pub fn is_stubbed_kind(&self, kind: &str) -> bool {
        self.stub_kinds.iter().any(|stub| stub.kind == kind)
    }

    /// The interfaces the PSI rule `rule` implements, as simple names, including those
    /// inherited from its `extends` super rules and the global default.
    pub fn implements(&self, rule: usize) -> Vec<String> {
        let mut result = Vec::new();
        if let Some(default) = self.global_attr("implements") {
            result.extend(
                default
                    .as_text_list()
                    .into_iter()
                    .map(|name| simple_class_name(name).to_owned()),
            );
        }
        let mut current = Some(rule);
        let mut chain = Vec::new();
        while let Some(index) = current {
            if chain.contains(&index) {
                break;
            }
            chain.push(index);
            current = self.info[index]
                .super_rule
                .and_then(|super_rule| self.psi_rule(super_rule));
        }
        for index in chain.into_iter().rev() {
            if let Some(value) = self.rules[index].attr("implements") {
                for name in value.as_text_list() {
                    let name = simple_class_name(name).to_owned();
                    if !result.contains(&name) {
                        result.push(name);
                    }
                }
            }
        }
        result
    }

    /// The `hooks` attribute of `rule`: hook name and binder arguments.
    pub fn hooks(&self, rule: usize) -> Vec<(String, Vec<String>)> {
        let Some(AttrValue::List(entries)) = self.rules[rule].attr("hooks") else {
            return Vec::new();
        };
        entries
            .iter()
            .filter_map(|entry| {
                let name = entry.name.clone()?;
                let args = entry
                    .value
                    .as_text_list()
                    .into_iter()
                    .map(str::to_owned)
                    .collect();
                Some((name, args))
            })
            .collect()
    }

    /// The human readable rule name used in "expected" error messages, Grammar-Kit's
    /// `getRuleDisplayName`.
    pub fn display_name(&self, rule: usize, force: bool) -> Option<String> {
        let mut real = rule;
        let mut name = self.rules[rule]
            .attr("name")
            .and_then(AttrValue::as_text)
            .map(str::to_owned);
        if let Some(target) = name.as_deref().and_then(|name| self.rule(name))
            && target != rule
        {
            real = target;
            name = self.rules[target]
                .attr("name")
                .and_then(AttrValue::as_text)
                .map(str::to_owned);
        }
        let name = if name.is_some() || (!force && real == rule) {
            name
        } else {
            Some(
                kind_name(&self.rules[real].name)
                    .replace('_', " ")
                    .to_ascii_lowercase(),
            )
        };
        name.filter(|name| !name.is_empty())
            .map(|name| format!("<{name}>"))
    }
}

pub struct LexerTokens {
    pub tokens: Vec<String>,
    pub keywords: Vec<String>,
}

/// Extracts the token types returned by a JFlex specification, and the keyword tokens matched
/// by a single word literal (`"fn" { return FN; }`).
pub fn lexer_tokens(spec: &str) -> Result<LexerTokens> {
    let returns = Regex::new(r"return\s+([A-Z][A-Z0-9_]*)\s*;")?;
    let keyword =
        Regex::new(r#"(?m)^\s*"([A-Za-z][A-Za-z_]*)"\s*\{\s*return\s+([A-Z][A-Z0-9_]*)\s*;"#)?;
    let mut tokens = Vec::new();
    for captures in returns.captures_iter(spec) {
        let name = captures[1].to_owned();
        if !tokens.contains(&name) {
            tokens.push(name);
        }
    }
    let keywords = keyword
        .captures_iter(spec)
        .map(|captures| captures[2].to_owned())
        .collect();
    if tokens.is_empty() {
        bail!("the lexer specification returns no tokens");
    }
    Ok(LexerTokens { tokens, keywords })
}

/// Loads the grammar at `bnf_path` together with the `RustLexer.flex` next to it.
pub fn load(bnf_path: &std::path::Path) -> Result<Grammar> {
    let text = std::fs::read_to_string(bnf_path)
        .with_context(|| format!("failed to read {}", bnf_path.display()))?;
    let file = crate::bnf::parse(&text)
        .with_context(|| format!("failed to parse {}", bnf_path.display()))?;
    let lexer_path = bnf_path.with_file_name("RustLexer.flex");
    let lexer_spec = std::fs::read_to_string(&lexer_path)
        .with_context(|| format!("failed to read {}", lexer_path.display()))?;
    Grammar::new(file, &lexer_spec)
}
