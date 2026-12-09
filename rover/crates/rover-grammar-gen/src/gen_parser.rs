//! Emits `generated_parser.rs`: a recursive descent parser with compact expression parsing
//! over `crate::builder::PsiBuilder`, mirroring the code Grammar-Kit's `ParserGenerator` and
//! `ExpressionGeneratorHelper` generate.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use anyhow::{Result, anyhow, bail};

use crate::attr_pattern::AttrPattern;
use crate::bnf::{AttrValue, Expr, Modifier};
use crate::first;
use crate::grammar::{ConsumeType, ExpressionInfo, Grammar, OperatorType};
use crate::naming::{fn_name, kind_name, snake, upper_camel};
use crate::writer::CodeWriter;

const UTIL: &str = "rust_parser_util";

/// The maximum number of tokens in a first check, Grammar-Kit's `generateFirstCheck` default.
const MAX_FIRST_CHECK_TOKENS: usize = 50;

/// The kind of an argument passed to an external parser utility.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum ArgKind {
    Parser,
    Enum(String),
    Str,
}

/// The generated parser together with the API it expects from `rust_parser_util`.
#[derive(Debug, Default)]
pub struct ParserOutput {
    pub code: String,
    /// External utility functions and the kinds of their extra arguments.
    pub externals: BTreeMap<String, Vec<ArgKind>>,
    /// Mode enums referenced by external calls and the variants used.
    pub enums: BTreeMap<String, BTreeSet<String>>,
    /// Whitespace and comment binders referenced by `hooks`.
    pub binders: BTreeSet<String>,
}

pub fn generate(grammar: &Grammar) -> Result<ParserOutput> {
    let mut generator = ParserGenerator {
        grammar,
        out: CodeWriter::default(),
        functions: HashMap::new(),
        output: ParserOutput::default(),
    };
    generator.generate()?;
    let body = std::mem::take(&mut generator.out).finish();
    let mut out = CodeWriter::new();
    let mut builder_imports = Vec::new();
    if body.contains("Hook::") {
        builder_imports.push("Hook");
    }
    builder_imports.extend(["Modifiers"]);
    if body.contains("Parser<") {
        builder_imports.push("Parser");
    }
    builder_imports.extend(["PsiBuilder", "true_condition"]);
    out.line(format!(
        "use crate::builder::{{{}}};",
        builder_imports.join(", ")
    ));
    out.line("use crate::generated::syntax_kind::SyntaxKind::{self, *};");
    out.line(format!("use crate::parser::{UTIL};"));
    out.line("use crate::token_set::TokenSet;");
    out.blank();
    let mut code = out.finish();
    code.push('\n');
    code.push_str(&body);
    generator.output.code = code;
    Ok(generator.output)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NodeType {
    Sequence,
    Choice,
    Optional,
    ZeroOrMore,
    OneOrMore,
    And,
    Not,
}

impl NodeType {
    fn of(expr: &Expr) -> NodeType {
        match expr {
            Expr::Choice(_) => NodeType::Choice,
            Expr::Optional(_) => NodeType::Optional,
            Expr::ZeroOrMore(_) => NodeType::ZeroOrMore,
            Expr::OneOrMore(_) => NodeType::OneOrMore,
            Expr::And(_) => NodeType::And,
            Expr::Not(_) => NodeType::Not,
            Expr::Sequence(_)
            | Expr::Reference(_)
            | Expr::Literal { .. }
            | Expr::External { .. } => NodeType::Sequence,
        }
    }
}

/// Grammar-Kit's `PinMatcher`: the `pin` attribute as a 1-based index or a pattern matched
/// against the text of sequence items.
struct PinMatcher {
    index: Option<usize>,
    pattern: Option<AttrPattern>,
    text: String,
}

impl PinMatcher {
    fn new(value: Option<&AttrValue>) -> Result<PinMatcher> {
        let mut matcher = PinMatcher {
            index: None,
            pattern: None,
            text: String::new(),
        };
        match value {
            None => {}
            Some(AttrValue::Number(index)) => {
                matcher.index = Some(usize::try_from(*index)?);
                matcher.text = index.to_string();
            }
            Some(value) => {
                let text = value
                    .as_text()
                    .ok_or_else(|| anyhow!("unsupported pin value {value:?}"))?;
                matcher.pattern = Some(AttrPattern::new(&unescape(text))?);
                matcher.text = format!("{text:?}");
            }
        }
        Ok(matcher)
    }

    fn active(&self) -> bool {
        self.index.is_some_and(|index| index > 0) || self.pattern.is_some()
    }

    fn matches(&self, index: usize, child: &Expr) -> bool {
        self.index == Some(index + 1)
            || self
                .pattern
                .as_ref()
                .is_some_and(|pattern| pattern.matches(&child.to_string()))
    }

    /// Pinning the last item is trivial, so only earlier ones count.
    fn should_generate(&self, children: &[&Expr]) -> bool {
        children
            .iter()
            .take(children.len().saturating_sub(1))
            .enumerate()
            .any(|(index, child)| self.matches(index, child))
    }
}

fn unescape(text: &str) -> String {
    let mut result = String::new();
    let mut chars = text.chars();
    while let Some(char) = chars.next() {
        if char == '\\' {
            match chars.next() {
                Some('n') => result.push('\n'),
                Some('t') => result.push('\t'),
                Some(other) => result.push(other),
                None => result.push('\\'),
            }
        } else {
            result.push(char);
        }
    }
    result
}

/// Whether the expression is called inline instead of getting a parsing function of its own.
fn is_inline(expr: &Expr) -> bool {
    matches!(
        expr,
        Expr::Reference(_) | Expr::Literal { .. } | Expr::External { .. }
    )
}

struct ParserGenerator<'g> {
    grammar: &'g Grammar,
    out: CodeWriter,
    /// Generated function names and the Grammar-Kit names they were derived from.
    functions: HashMap<String, String>,
    output: ParserOutput,
}

impl ParserGenerator<'_> {
    fn generate(&mut self) -> Result<()> {
        self.write_entry_points()?;
        for rule in 0..self.grammar.rules.len() {
            let rule_ref = &self.grammar.rules[rule];
            if rule_ref.has(Modifier::Fake) || rule_ref.has(Modifier::External) {
                continue;
            }
            if let Some(info) = &self.grammar.expression {
                if info.root == rule {
                    let info = info.clone();
                    self.write_expression(&info)?;
                    continue;
                }
                if info.groups.contains(&rule)
                    || info
                        .operator(rule)
                        .is_some_and(|operator| operator.kind != OperatorType::Atom)
                {
                    continue;
                }
            }
            let name = rule_ref.name.clone();
            let expr = rule_ref.expr.clone();
            self.write_node(rule, &expr, &name, true)?;
        }
        Ok(())
    }

    fn write_entry_points(&mut self) -> Result<()> {
        let grammar = self.grammar;
        let root_fn = fn_name(&grammar.rules[grammar.root()].name);
        self.out.lines([
            "/// Parses the tokens of `builder` into a tree whose root node has the kind `root`,",
            "/// Grammar-Kit's `parseLight`. Extra roots are parsed with their own rule, every other",
            "/// root with the grammar root rule.",
            "pub fn parse(builder: &mut PsiBuilder, root: SyntaxKind) {",
            "let marker = builder.enter_section(0, Modifiers::COLLAPSE, None, None);",
            "let result = parse_root(builder, root, 0);",
            "builder.exit_section(0, Some(marker), Some(root.raw()), result, true, Some(&true_condition));",
            "}",
        ]);
        self.out.blank();
        self.out.line(
            "fn parse_root(builder: &mut PsiBuilder, root: SyntaxKind, level: i32) -> bool {",
        );
        self.out.line("match root {");
        for rule in 0..grammar.rules.len() {
            if grammar.info[rule].extra_root {
                let kind = grammar.info[rule].kind.as_ref().ok_or_else(|| {
                    anyhow!(
                        "extra root `{}` has no element type",
                        grammar.rules[rule].name
                    )
                })?;
                self.out.line(format!(
                    "{kind} => {}(builder, level + 1),",
                    fn_name(&grammar.rules[rule].name)
                ));
            }
        }
        self.out
            .line(format!("_ => {root_fn}(builder, level + 1),"));
        self.out.line("}");
        self.out.line("}");
        self.out.blank();
        self.out
            .line("/// Element types extending one another, Grammar-Kit's `EXTENDS_SETS_`.");
        self.out.line("pub static EXTENDS_SETS: &[TokenSet] = &[");
        for root in grammar.hierarchy_roots() {
            let kinds: Vec<String> = grammar
                .extends_set(root)
                .iter()
                .map(|kind| format!("{kind}.raw()"))
                .collect();
            self.out
                .line(format!("TokenSet::new(&[{}]),", kinds.join(", ")));
        }
        self.out.line("];");
        self.out.blank();
        Ok(())
    }

    fn register_function(&mut self, rust_name: &str, grammar_name: &str) -> Result<()> {
        if let Some(existing) = self
            .functions
            .insert(rust_name.to_owned(), grammar_name.to_owned())
            && existing != grammar_name
        {
            bail!(
                "parsing functions `{existing}` and `{grammar_name}` are both named `{rust_name}`"
            );
        }
        Ok(())
    }

    /// Meta parameters of `rule` used by `expr`, in declaration order.
    fn used_params(&self, rule: usize, expr: &Expr) -> Vec<String> {
        let params = self.grammar.meta_params(rule);
        let mut used = Vec::new();
        expr.walk(&mut |expr| {
            if let Expr::External { name, args } = expr
                && args.is_empty()
                && params.contains(name)
                && !used.contains(name)
            {
                used.push(name.clone());
            }
        });
        params
            .into_iter()
            .filter(|param| used.contains(param))
            .collect()
    }

    #[allow(clippy::too_many_arguments)]
    fn write_function(
        &mut self,
        comment: &str,
        is_public: bool,
        grammar_name: &str,
        params: &[String],
        extra_params: &str,
        body: Vec<String>,
    ) -> Result<()> {
        let rust_name = fn_name(grammar_name);
        self.register_function(&rust_name, grammar_name)?;
        let text = body.join("\n");
        let builder = if text.contains("builder") {
            "builder"
        } else {
            "_builder"
        };
        let level = if text.contains("level") {
            "level"
        } else {
            "_level"
        };
        let params: String = params
            .iter()
            .map(|param| format!(", {}: Parser<'_>", snake(param)))
            .collect();
        self.out.line(format!("// {comment}"));
        self.out.line(format!(
            "{}fn {rust_name}({builder}: &mut PsiBuilder, {level}: i32{params}{extra_params}) -> bool {{",
            if is_public { "pub " } else { "" }
        ));
        self.out.lines(body);
        self.out.line("}");
        self.out.blank();
        Ok(())
    }

    fn write_node(&mut self, rule: usize, expr: &Expr, name: &str, is_top: bool) -> Result<()> {
        let grammar = self.grammar;
        let rule_ref = &grammar.rules[rule];
        let is_private = !is_top || grammar.is_private(rule);
        let is_left = is_top && rule_ref.has(Modifier::Left);
        let is_left_inner = is_left && (is_private || rule_ref.has(Modifier::Inner));
        let is_upper = !is_private && rule_ref.has(Modifier::Upper);
        let recover = if is_top {
            grammar
                .attr(rule, "recoverWhile")
                .and_then(AttrValue::as_text)
                .map(str::to_owned)
        } else {
            None
        };
        let hooks = if is_top {
            grammar.hooks(rule)
        } else {
            Vec::new()
        };
        let can_collapse =
            !is_private && (!is_left || is_left_inner) && is_top && grammar.collapsible(rule);
        let kind = if is_private {
            None
        } else {
            grammar.info[rule].kind.clone()
        };
        let single = is_inline(expr);
        let (children, mut node_type): (Vec<&Expr>, NodeType) = if single {
            (vec![expr], NodeType::Sequence)
        } else {
            (expr.children().iter().collect(), NodeType::of(expr))
        };
        let mut frame_name = if !children.is_empty() && is_top && !rule_ref.has(Modifier::Meta) {
            grammar.display_name(rule, !is_private)
        } else {
            None
        };
        let params = if is_top {
            grammar.meta_params(rule)
        } else {
            self.used_params(rule, expr)
        };
        let comment = expr.to_string();

        if single && is_private && !is_left_inner && recover.is_none() && frame_name.is_none() {
            let call = self.call(rule, expr, &format!("{name}_0"))?;
            self.write_function(&comment, is_top, name, &params, "", vec![call])?;
            return self.write_children(rule, &children, name);
        }
        if children.is_empty() {
            if is_private && !is_left_inner && recover.is_none() {
                self.write_function(&comment, is_top, name, &params, "", vec!["true".to_owned()])?;
                return Ok(());
            }
            node_type = NodeType::Sequence;
        }

        let mut body = vec![
            format!("if !builder.recursion_guard(level, {name:?}) {{"),
            "return false;".to_owned(),
            "}".to_owned(),
        ];
        if recover.is_none() && is_top {
            let (check, name) = self.first_check(rule, frame_name, true, true);
            frame_name = name;
            body.extend(check);
        }
        let pin_value = if node_type == NodeType::Sequence {
            grammar.pin(rule, if is_top { &rule_ref.name } else { name })?
        } else {
            None
        };
        let pin_matcher = PinMatcher::new(pin_value)?;
        let pinned = pin_matcher.active() && pin_matcher.should_generate(&children);
        let always_true = matches!(node_type, NodeType::Optional | NodeType::ZeroOrMore);

        let mut modifiers = Vec::new();
        if can_collapse {
            modifiers.push("COLLAPSE");
        }
        if is_left_inner {
            modifiers.push("LEFT_INNER");
        } else if is_left {
            modifiers.push("LEFT");
        }
        match node_type {
            NodeType::And => modifiers.push("AND"),
            NodeType::Not => modifiers.push("NOT"),
            _ => {}
        }
        if is_upper {
            modifiers.push("UPPER");
        }
        let none_modifier = modifiers.is_empty() && (pinned || frame_name.is_some());
        let section_required = !always_true || !is_private || is_left || recover.is_some();
        let section_simple = section_required
            && modifiers.is_empty()
            && !none_modifier
            && recover.is_none()
            && frame_name.is_none();
        let section_dropped = section_simple
            && node_type == NodeType::Choice
            && kind.is_none()
            && children.iter().all(|child| !self.rollback_required(child));
        let kind_arg = kind
            .as_ref()
            .map_or("None".to_owned(), |kind| format!("Some({kind}.raw())"));
        if section_simple {
            if !section_dropped {
                body.push("let marker = builder.enter_section_simple();".to_owned());
            }
        } else if section_required {
            let modifiers = if modifiers.is_empty() {
                "Modifiers::empty()".to_owned()
            } else {
                modifiers
                    .iter()
                    .map(|modifier| format!("Modifiers::{modifier}"))
                    .collect::<Vec<_>>()
                    .join(" | ")
            };
            let frame_arg = frame_name
                .as_ref()
                .map_or("None".to_owned(), |frame| format!("Some({frame:?})"));
            body.push(format!(
                "let marker = builder.enter_section(level, {modifiers}, {kind_arg}, {frame_arg});"
            ));
        }

        let mut result = ResultVar::default();
        let last = children.len().saturating_sub(1);
        let mut skip = 0;
        let mut pin_applied = false;
        let mut pin_index = 0;
        for (index, &child) in children.iter().enumerate() {
            let child_name = format!("{name}_{index}");
            match node_type {
                NodeType::Choice => {
                    let call = self.call(rule, child, &child_name)?;
                    if index == 0 {
                        result.declare(&mut body, call);
                    } else {
                        result.assign(&mut body, format!("result || {call}"));
                    }
                }
                NodeType::Sequence => {
                    if skip == 0 {
                        let mut call = self.call(rule, child, &child_name)?;
                        if let Some((sequence, skipped)) =
                            self.token_sequence(rule, &children, index, &pin_matcher, pin_applied)
                        {
                            call = sequence;
                            skip = skipped;
                        }
                        let reported =
                            format!("{{ let parsed = {call}; builder.report_error(parsed) }}");
                        if index == 0 {
                            result.declare(&mut body, call);
                        } else if pin_applied {
                            let value = if index == last {
                                if index == pin_index + 1 {
                                    format!("result && {call}")
                                } else {
                                    format!("pinned && {call} && result")
                                }
                            } else if index == pin_index + 1 {
                                format!("result && {reported}")
                            } else {
                                format!("pinned && {reported} && result")
                            };
                            result.assign(&mut body, value);
                        } else {
                            result.assign(&mut body, format!("result && {call}"));
                        }
                    } else {
                        skip -= 1;
                        if pin_applied && index == pin_index + 1 {
                            pin_index += 1;
                        }
                    }
                    if pinned && !pin_applied && pin_matcher.matches(index, child) {
                        pin_applied = true;
                        pin_index = index;
                        body.push(format!(
                            "let pinned = result; // pin = {}",
                            pin_matcher.text
                        ));
                    }
                }
                NodeType::Optional => {
                    let call = self.call(rule, child, &child_name)?;
                    body.push(format!("{call};"));
                }
                NodeType::ZeroOrMore | NodeType::OneOrMore => {
                    let call = self.call(rule, child, &child_name)?;
                    let repeat = [
                        "loop {".to_owned(),
                        "let position = builder.current_position();".to_owned(),
                        format!("if !{call} {{"),
                        "break;".to_owned(),
                        "}".to_owned(),
                        format!("if !builder.empty_element_parsed_guard({name:?}, position) {{"),
                        "break;".to_owned(),
                        "}".to_owned(),
                        "}".to_owned(),
                    ];
                    if node_type == NodeType::OneOrMore {
                        result.declare(&mut body, call);
                        body.push("if result {".to_owned());
                        body.extend(repeat);
                        body.push("}".to_owned());
                    } else {
                        body.extend(repeat);
                    }
                }
                NodeType::And => {
                    let call = self.call(rule, child, &child_name)?;
                    result.declare(&mut body, call);
                }
                NodeType::Not => {
                    let call = self.call(rule, child, &child_name)?;
                    result.declare(&mut body, format!("!{call}"));
                }
            }
        }

        if section_required {
            for (hook, args) in &hooks {
                let hook = self.hook(hook, args)?;
                body.push(format!("builder.register_hook({hook});"));
            }
            let result_ref = if always_true { "true" } else { "result" };
            if section_simple {
                if !section_dropped {
                    body.push(format!(
                        "builder.exit_section_simple(marker, {kind_arg}, {result_ref});"
                    ));
                }
            } else {
                let pinned_ref = if pinned { "pinned" } else { "false" };
                let recover_arg = match &recover {
                    Some(recover) => {
                        let target = grammar.rule(recover).ok_or_else(|| {
                            anyhow!(
                                "rule `{}`: unknown recoverWhile rule `{recover}`",
                                rule_ref.name
                            )
                        })?;
                        format!("Some(&{})", fn_name(&grammar.rules[target].name))
                    }
                    None => "None".to_owned(),
                };
                body.push(format!(
                    "builder.exit_section(level, Some(marker), None, {result_ref}, {pinned_ref}, {recover_arg});"
                ));
            }
        }
        body.push(if always_true {
            "true".to_owned()
        } else if pinned {
            "result || pinned".to_owned()
        } else {
            "result".to_owned()
        });
        result.finish(&mut body);
        self.write_function(&comment, is_top, name, &params, "", body)?;
        self.write_children(rule, &children, name)
    }

    /// Grammar-Kit's `generateFirstCheck`: a guard returning early when the next token cannot
    /// start `rule`, together with the frame name to use for the rule. The frame name is
    /// dropped when the check is on a single token and the rule has no explicit name.
    fn first_check(
        &self,
        rule: usize,
        frame_name: Option<String>,
        skip_if_one: bool,
        public_rule_opaque: bool,
    ) -> (Vec<String>, Option<String>) {
        let grammar = self.grammar;
        let first = first::rule_first(grammar, rule, public_rule_opaque);
        let Some(tokens) = first
            .checkable()
            .filter(|tokens| tokens.len() <= MAX_FIRST_CHECK_TOKENS)
        else {
            return (Vec::new(), frame_name);
        };
        let drop_frame_name =
            skip_if_one && tokens.len() == 1 && grammar.display_name(rule, false).is_none();
        let frame_name = if drop_frame_name { None } else { frame_name };
        let kinds: Vec<String> = tokens
            .iter()
            .map(|token| format!("{token}.raw()"))
            .collect();
        let kinds = kinds.join(", ");
        let check = match (grammar.consume_type(rule), &frame_name) {
            (ConsumeType::Fast, _) => format!("builder.next_token_is_any_fast(&[{kinds}])"),
            (ConsumeType::Smart, _) => format!("builder.next_token_is_any_smart(&[{kinds}])"),
            (ConsumeType::Default, Some(frame)) => {
                format!("builder.next_token_is_any(Some({frame:?}), &[{kinds}])")
            }
            (ConsumeType::Default, None) if tokens.len() == 1 => {
                format!("builder.next_token_is({kinds})")
            }
            (ConsumeType::Default, None) => format!("builder.next_token_is_any(None, &[{kinds}])"),
        };
        (
            vec![
                format!("if !{check} {{"),
                "return false;".to_owned(),
                "}".to_owned(),
            ],
            frame_name,
        )
    }

    fn write_children(&mut self, rule: usize, children: &[&Expr], name: &str) -> Result<()> {
        for (index, child) in children.iter().enumerate() {
            self.write_child(rule, child, &format!("{name}_{index}"))?;
        }
        Ok(())
    }

    /// Writes the parsing functions needed by a call of `expr` named `name`.
    fn write_child(&mut self, rule: usize, expr: &Expr, name: &str) -> Result<()> {
        if !is_inline(expr) {
            return self.write_node(rule, expr, name, false);
        }
        if let Expr::External { args, .. } = expr {
            for (index, arg) in args.iter().enumerate() {
                if self.arg_needs_function(rule, arg) {
                    self.write_node(rule, arg, &format!("{name}_{}", index + 1), false)?;
                }
            }
        }
        Ok(())
    }

    fn rollback_required(&self, expr: &Expr) -> bool {
        match expr {
            Expr::Literal { .. } => false,
            Expr::Reference(name) => self
                .grammar
                .rule(name)
                .is_some_and(|rule| self.grammar.rules[rule].has(Modifier::External)),
            _ => true,
        }
    }

    fn consume_token(&self, rule: usize, kind: &str) -> String {
        let suffix = self.grammar.consume_type(rule).suffix();
        format!("builder.consume_token{suffix}({kind}.raw())")
    }

    /// Merges a run of plain tokens starting at `start` into one `consume_tokens` call, returning
    /// the call and the number of further items it covers.
    fn token_sequence(
        &self,
        rule: usize,
        children: &[&Expr],
        start: usize,
        pin_matcher: &PinMatcher,
        pin_applied: bool,
    ) -> Option<(String, usize)> {
        if start + 1 >= children.len() {
            return None;
        }
        let mut kinds = Vec::new();
        let mut pin: i64 = if pin_applied { -1 } else { 0 };
        for (index, child) in children.iter().enumerate().skip(start) {
            let token = match child {
                Expr::Reference(name) if self.grammar.is_token(name) => kind_name(name),
                Expr::Literal {
                    text,
                    double_quoted: false,
                } => match self.grammar.token_for_text(text) {
                    Some(token) => kind_name(token),
                    None => break,
                },
                _ => break,
            };
            kinds.push(format!("{token}.raw()"));
            if !pin_applied && pin == 0 && pin_matcher.matches(index, child) {
                pin = (index - start + 1) as i64;
            }
        }
        if kinds.len() < 2 {
            return None;
        }
        Some((
            format!(
                "builder.consume_tokens{}({pin}, &[{}])",
                // There is no fast variant: like Grammar-Kit, fast rules consume the first
                // token of a run fast and the rest normally.
                match self.grammar.consume_type(rule) {
                    ConsumeType::Smart | ConsumeType::Fast => "_smart",
                    ConsumeType::Default => "",
                },
                kinds.join(", ")
            ),
            kinds.len() - 1,
        ))
    }

    fn hook(&mut self, hook: &str, args: &[String]) -> Result<String> {
        let mut binders = Vec::new();
        for arg in args {
            self.output.binders.insert(arg.clone());
            binders.push(format!("{UTIL}::{arg}"));
        }
        Ok(match (hook, binders.as_slice()) {
            ("leftBinder", [binder]) => format!("Hook::LeftBinder({binder})"),
            ("rightBinder", [binder]) => format!("Hook::RightBinder({binder})"),
            ("wsBinders", [left, right]) => format!("Hook::WsBinders({left}, {right})"),
            _ => bail!("unsupported hook `{hook}` with {} arguments", args.len()),
        })
    }

    /// Renders the call parsing `expr`; `name` is the function the expression gets if it needs
    /// one.
    fn call(&mut self, rule: usize, expr: &Expr, name: &str) -> Result<String> {
        let grammar = self.grammar;
        let params = grammar.meta_params(rule);
        Ok(match expr {
            Expr::Reference(reference) => match grammar.rule(reference) {
                Some(target) => self.rule_call(rule, target, name)?,
                None => self.consume_token(rule, &kind_name(reference)),
            },
            Expr::Literal { text, .. } => match grammar.token_for_text(text) {
                Some(token) => self.consume_token(rule, &kind_name(token)),
                None => {
                    let suffix = grammar.consume_type(rule).suffix();
                    format!("builder.consume_token_text{suffix}({:?})", unescape(text))
                }
            },
            Expr::External {
                name: external,
                args,
            } => {
                if args.is_empty() && params.contains(external) {
                    format!("{}(builder, level)", snake(external))
                } else if let Some(target) = grammar.rule(external) {
                    if grammar.rules[target].has(Modifier::Meta) {
                        let args = self.args(rule, args, name, None)?;
                        format!("{}(builder, level + 1{args})", fn_name(external))
                    } else {
                        self.rule_call(rule, target, name)?
                    }
                } else {
                    let args = self.args(rule, args, name, Some(external))?;
                    format!("{UTIL}::{}(builder, level + 1{args})", fn_name(external))
                }
            }
            _ => {
                let used = self.used_params(rule, expr);
                let params: String = used
                    .iter()
                    .map(|param| format!(", {}", snake(param)))
                    .collect();
                format!("{}(builder, level + 1{params})", fn_name(name))
            }
        })
    }

    fn rule_call(&mut self, rule: usize, target: usize, name: &str) -> Result<String> {
        let grammar = self.grammar;
        let target_rule = &grammar.rules[target];
        if let Some(info) = &grammar.expression {
            if info.root == target {
                return Ok(format!(
                    "{}(builder, level + 1, -1)",
                    fn_name(&target_rule.name)
                ));
            }
            if let Some(operator) = info.operator(target)
                && matches!(
                    operator.kind,
                    OperatorType::Binary | OperatorType::Postfix | OperatorType::NAry
                )
            {
                bail!(
                    "rule `{}` refers to the {:?} operator `{}`",
                    grammar.rules[rule].name,
                    operator.kind,
                    target_rule.name
                );
            }
        }
        if target_rule.has(Modifier::Fake) {
            bail!(
                "rule `{}` refers to the fake rule `{}`",
                grammar.rules[rule].name,
                target_rule.name
            );
        }
        if target_rule.has(Modifier::Meta) {
            bail!(
                "rule `{}` refers to the meta rule `{}` without <<>>",
                grammar.rules[rule].name,
                target_rule.name
            );
        }
        if target_rule.has(Modifier::External) {
            // `external Rule ::= method arg*` calls the method with the given arguments.
            let items: Vec<Expr> = match &target_rule.expr {
                Expr::Sequence(items) => items.clone(),
                expr => vec![expr.clone()],
            };
            let Some((Expr::Reference(method), args)) = items.split_first() else {
                bail!("external rule `{}` must name a method", target_rule.name);
            };
            let args = self.args(target, args, name, Some(method))?;
            return Ok(format!(
                "{UTIL}::{}(builder, level + 1{args})",
                fn_name(method)
            ));
        }
        Ok(format!(
            "{}(builder, level + 1)",
            fn_name(&target_rule.name)
        ))
    }

    fn arg_needs_function(&self, rule: usize, arg: &Expr) -> bool {
        match arg {
            Expr::Reference(name) => self
                .grammar
                .rule(name)
                .is_none_or(|target| self.grammar.rules[target].has(Modifier::External)),
            Expr::Literal { .. } => false,
            Expr::External { name, args } => {
                !(args.is_empty() && self.grammar.meta_params(rule).contains(name))
            }
            _ => true,
        }
    }

    /// Renders the extra arguments of an external or meta call, recording the signature of
    /// external utilities.
    fn args(
        &mut self,
        rule: usize,
        args: &[Expr],
        name: &str,
        external: Option<&str>,
    ) -> Result<String> {
        let mut rendered = String::new();
        let mut kinds = Vec::new();
        for (index, arg) in args.iter().enumerate() {
            let arg_name = format!("{name}_{}", index + 1);
            let (value, kind) = match arg {
                Expr::Literal {
                    text,
                    double_quoted: false,
                } if external.is_some() => self.java_constant(text)?,
                Expr::Literal {
                    text,
                    double_quoted: true,
                } if external.is_some() => (format!("{:?}", unescape(text)), ArgKind::Str),
                _ => (self.parser_arg(rule, arg, &arg_name)?, ArgKind::Parser),
            };
            rendered.push_str(", ");
            rendered.push_str(&value);
            kinds.push(kind);
        }
        if let Some(external) = external {
            let external = fn_name(external);
            match self.output.externals.get(&external) {
                Some(existing) if *existing != kinds => {
                    bail!("external `{external}` is called with different arguments")
                }
                _ => {
                    self.output.externals.insert(external, kinds);
                }
            }
        }
        Ok(rendered)
    }

    fn parser_arg(&mut self, rule: usize, arg: &Expr, name: &str) -> Result<String> {
        let grammar = self.grammar;
        if let Expr::External { name: param, args } = arg
            && args.is_empty()
            && grammar.meta_params(rule).contains(param)
        {
            return Ok(snake(param));
        }
        if let Expr::Reference(reference) = arg
            && let Some(target) = grammar.rule(reference)
            && !grammar.rules[target].has(Modifier::External)
        {
            let call = self.rule_call(rule, target, name)?;
            if grammar
                .expression
                .as_ref()
                .is_some_and(|info| info.root == target)
            {
                return Ok(format!("&|builder: &mut PsiBuilder, level: i32| {call}"));
            }
            return Ok(format!("&{}", fn_name(reference)));
        }
        let used = self.used_params(rule, arg);
        if used.is_empty() {
            Ok(format!("&{}", fn_name(name)))
        } else {
            let params: String = used
                .iter()
                .map(|param| format!(", {}", snake(param)))
                .collect();
            Ok(format!(
                "&|builder: &mut PsiBuilder, level: i32| {}(builder, level{params})",
                fn_name(name)
            ))
        }
    }

    /// Translates a Java constant passed to an external utility (`'TypeQualsMode.ON'`, or a
    /// bare constant of the statically imported enum) to a Rust enum variant path.
    fn java_constant(&mut self, text: &str) -> Result<(String, ArgKind)> {
        let segments: Vec<&str> = text.split('.').collect();
        let (enum_name, constant) = match segments.as_slice() {
            [constant] => (
                self.grammar
                    .static_import_enum
                    .clone()
                    .ok_or_else(|| anyhow!("constant `{text}` needs a static import"))?,
                *constant,
            ),
            [enum_name, constant] => ((*enum_name).to_owned(), *constant),
            _ => bail!("unsupported external argument `{text}`"),
        };
        if constant.is_empty()
            || !constant
                .chars()
                .all(|char| char.is_ascii_uppercase() || char.is_ascii_digit() || char == '_')
        {
            bail!("unsupported external argument `{text}`");
        }
        let variant = upper_camel(constant);
        self.output
            .enums
            .entry(enum_name.clone())
            .or_default()
            .insert(variant.clone());
        Ok((
            format!("{UTIL}::{enum_name}::{variant}"),
            ArgKind::Enum(enum_name),
        ))
    }

    fn write_expression(&mut self, info: &ExpressionInfo) -> Result<()> {
        let grammar = self.grammar;
        let root_name = grammar.rules[info.root].name.clone();
        let root_fn = fn_name(&root_name);
        let kernel_name = format!("{root_name}_0");
        let kernel_fn = fn_name(&kernel_name);

        let mut table = vec![
            format!("Expression root: {root_name}"),
            "Operator priority table:".to_owned(),
        ];
        for priority in 0..info.priority_count {
            let operators: Vec<String> = info
                .operators
                .iter()
                .filter(|operator| operator.priority == priority)
                .map(|operator| {
                    format!("{:?}({})", operator.kind, grammar.rules[operator.rule].name)
                })
                .collect();
            table.push(format!("{priority}: {}", operators.join(" ")));
        }

        let frame_name = grammar.display_name(info.root, true);
        let mut body = vec![
            format!("if !builder.recursion_guard(level, {root_name:?}) {{"),
            "return false;".to_owned(),
            "}".to_owned(),
        ];
        if let Some(frame) = &frame_name {
            body.push(format!("builder.add_variant_text({frame:?});"));
        }
        let frame_arg = frame_name
            .as_ref()
            .map_or("None".to_owned(), |frame| format!("Some({frame:?})"));
        body.push(format!(
            "let marker = builder.enter_section(level, Modifiers::empty(), None, {frame_arg});"
        ));
        let mut result = ResultVar::default();
        for operator in &info.operators {
            if matches!(operator.kind, OperatorType::Atom | OperatorType::Prefix) {
                let call = format!(
                    "{}(builder, level + 1)",
                    fn_name(&grammar.rules[operator.rule].name)
                );
                if result.declared {
                    result.assign(&mut body, format!("result || {call}"));
                } else {
                    result.declare(&mut body, call);
                }
            }
        }
        if !result.declared {
            bail!("expression root `{root_name}` has no atoms");
        }
        body.push("let pinned = result;".to_owned());
        result.assign(
            &mut body,
            format!("result && {kernel_fn}(builder, level + 1, priority)"),
        );
        body.push(
            "builder.exit_section(level, Some(marker), None, result, pinned, None);".to_owned(),
        );
        body.push("result || pinned".to_owned());
        result.finish(&mut body);
        let comment = table.join("\n// ");
        self.write_function(&comment, true, &root_name, &[], ", priority: i32", body)?;

        let mut body = vec![
            format!("if !builder.recursion_guard(level, {kernel_name:?}) {{"),
            "return false;".to_owned(),
            "}".to_owned(),
        ];
        let mut branches = Vec::new();
        let mut seen_calls = Vec::new();
        for operator in &info.operators {
            if !matches!(
                operator.kind,
                OperatorType::Binary | OperatorType::Postfix | OperatorType::NAry
            ) {
                continue;
            }
            let rule_name = grammar.rules[operator.rule].name.clone();
            let operator_expr = operator
                .operator
                .clone()
                .ok_or_else(|| anyhow!("operator `{rule_name}` has no operator expression"))?;
            let operator_call =
                self.call(operator.rule, &operator_expr, &format!("{rule_name}_0"))?;
            if seen_calls.contains(&operator_call) {
                continue;
            }
            seen_calls.push(operator_call.clone());
            let kind = grammar.info[operator.rule]
                .kind
                .clone()
                .ok_or_else(|| anyhow!("operator `{rule_name}` has no element type"))?;
            let tail_call = match &operator.tail {
                Some(tail) => Some(self.call(operator.rule, tail, &format!("{rule_name}_1"))?),
                None => None,
            };
            let priority = operator.priority;
            let mut branch = vec![format!("if priority < {priority} && {operator_call} {{")];
            match operator.kind {
                OperatorType::Binary => {
                    let operand = if operator.right_associative {
                        priority as i64 - 1
                    } else {
                        priority as i64
                    };
                    let operand_call = format!("{root_fn}(builder, level, {operand})");
                    match &tail_call {
                        Some(tail_call) => {
                            branch.push(format!(
                                "result = {{ let parsed = {operand_call}; builder.report_error(parsed) }};"
                            ));
                            branch.push(format!("result = {tail_call} && result;"));
                        }
                        None => branch.push(format!("result = {operand_call};")),
                    }
                }
                OperatorType::NAry => {
                    branch.push("loop {".to_owned());
                    branch.push(format!(
                        "result = {{ let parsed = {root_fn}(builder, level, {priority}); builder.report_error(parsed) }};"
                    ));
                    if let Some(tail_call) = &tail_call {
                        branch.push(format!("result = {tail_call} && result;"));
                    }
                    branch.push(format!("if !{operator_call} {{"));
                    branch.push("break;".to_owned());
                    branch.push("}".to_owned());
                    branch.push("}".to_owned());
                }
                _ => branch.push("result = true;".to_owned()),
            }
            branch.push(format!(
                "builder.exit_section(level, Some(marker), Some({kind}.raw()), result, true, None);"
            ));
            branches.push(branch);
        }
        if branches.is_empty() {
            body.push("true".to_owned());
        } else {
            body.push("let mut result = true;".to_owned());
            body.push("loop {".to_owned());
            body.push(
                "let marker = builder.enter_section(level, Modifiers::LEFT, None, None);"
                    .to_owned(),
            );
            for (index, branch) in branches.into_iter().enumerate() {
                let mut lines = branch.into_iter();
                if let Some(first) = lines.next() {
                    body.push(if index == 0 {
                        first
                    } else {
                        format!("}} else {first}")
                    });
                }
                body.extend(lines);
            }
            body.push("} else {".to_owned());
            body.push(
                "builder.exit_section(level, Some(marker), None, false, false, None);".to_owned(),
            );
            body.push("break;".to_owned());
            body.push("}".to_owned());
            body.push("}".to_owned());
            body.push("result".to_owned());
        }
        self.write_function(
            &format!("{root_name} operators"),
            false,
            &kernel_name,
            &[],
            ", priority: i32",
            body,
        )?;

        for operator in &info.operators {
            let rule_name = grammar.rules[operator.rule].name.clone();
            match operator.kind {
                OperatorType::Atom => {}
                OperatorType::Prefix => self.write_prefix(info, operator.rule)?,
                _ => {
                    if let Some(operator_expr) = &operator.operator {
                        self.write_child(operator.rule, operator_expr, &format!("{rule_name}_0"))?;
                    }
                    if let Some(tail) = &operator.tail {
                        self.write_child(operator.rule, tail, &format!("{rule_name}_1"))?;
                    }
                }
            }
        }
        Ok(())
    }

    fn write_prefix(&mut self, info: &ExpressionInfo, rule: usize) -> Result<()> {
        let grammar = self.grammar;
        let Some(operator) = info.operator(rule) else {
            return Ok(());
        };
        let rule_name = grammar.rules[rule].name.clone();
        let root_fn = fn_name(&grammar.rules[info.root].name);
        let kind = grammar.info[rule]
            .kind
            .clone()
            .ok_or_else(|| anyhow!("operator `{rule_name}` has no element type"))?;
        let operand = if operator.priority + 1 == info.priority_count {
            -1
        } else {
            operator.priority as i64
        };
        let operator_expr = operator
            .operator
            .clone()
            .ok_or_else(|| anyhow!("prefix operator `{rule_name}` has no operator expression"))?;
        let operator_call = self.call(rule, &operator_expr, &format!("{rule_name}_0"))?;
        let mut body = vec![
            format!("if !builder.recursion_guard(level, {rule_name:?}) {{"),
            "return false;".to_owned(),
            "}".to_owned(),
        ];
        let frame_name = grammar.display_name(rule, true);
        body.extend(self.first_check(rule, frame_name, false, false).0);
        body.extend([
            "let marker = builder.enter_section(level, Modifiers::empty(), None, None);".to_owned(),
            format!("let mut result = {operator_call};"),
            "let pinned = result;".to_owned(),
            format!("result = pinned && {root_fn}(builder, level, {operand});"),
        ]);
        if let Some(tail) = &operator.tail {
            let tail_call = self.call(rule, tail, &format!("{rule_name}_1"))?;
            body.push(format!(
                "result = pinned && {{ let parsed = {tail_call}; builder.report_error(parsed) }} && result;"
            ));
        }
        body.push(format!(
            "builder.exit_section(level, Some(marker), Some({kind}.raw()), result, pinned, None);"
        ));
        body.push("result || pinned".to_owned());
        self.write_function(
            &grammar.rules[rule].expr.to_string(),
            true,
            &rule_name,
            &[],
            "",
            body,
        )?;
        self.write_child(rule, &operator_expr, &format!("{rule_name}_0"))?;
        if let Some(tail) = &operator.tail {
            self.write_child(rule, tail, &format!("{rule_name}_1"))?;
        }
        Ok(())
    }
}

/// Tracks the `result` variable of a parsing function so that it is only declared mutable when
/// it is reassigned.
#[derive(Default)]
struct ResultVar {
    declared: bool,
    declaration: usize,
    reassigned: bool,
}

impl ResultVar {
    fn declare(&mut self, body: &mut Vec<String>, value: String) {
        self.declared = true;
        self.declaration = body.len();
        body.push(format!("let mut result = {value};"));
    }

    fn assign(&mut self, body: &mut Vec<String>, value: String) {
        self.reassigned = true;
        body.push(format!("result = {value};"));
    }

    fn finish(&self, body: &mut [String]) {
        if self.declared
            && !self.reassigned
            && let Some(line) = body.get_mut(self.declaration)
        {
            *line = line.replacen("let mut result", "let result", 1);
        }
    }
}
