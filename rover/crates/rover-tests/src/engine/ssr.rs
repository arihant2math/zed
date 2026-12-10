//! `SSBasedInspection`: the structural search inspection of the platform, which reports every
//! match of its search configurations. The search criteria are turned into a pattern with typed
//! variables and their constraints (`StringToConstraintsTransformer`), the pattern tree is built
//! and compiled by the Rust profile (`PatternCompiler`) and matched against every element of the
//! file by `RsMatchingVisitor`, driven by `GlobalMatchingVisitor` with a `SubstitutionHandler`
//! per typed variable.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use parking_lot::Mutex;
use regex::{Regex, RegexBuilder};
use rover_base::constants::RsLanguage;
use rover_base::text::TextRange;
use rover_db::RoverDb;
use rover_ide::framework::annotator::{
    LocalInspection, ProblemDescriptor, ProblemHighlightType, RsProblemsHolder,
};
use rover_ide::ssr::{
    CompiledPattern, GlobalCompilingVisitor, GlobalMatchingVisitor, MatchContext, MatchingHandler,
    MatchingStrategy, PatternTreeContext, RsCompiledPattern, RsStructuralSearchProfile,
    StructuralSearchProfile, SubstitutionHandler,
};
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use rustc_hash::FxHashMap;

/// A search pattern of the configuration that cannot be compiled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CriteriaError {
    Malformed(String),
    /// A constraint the Rust profile has no support for, e.g. `exprtype`.
    Unsupported(String),
}

/// The constraints of a typed variable, `MatchVariableConstraint`.
#[derive(Debug, Clone)]
struct VariableConstraint {
    name: String,
    min_count: usize,
    max_count: usize,
    regex: Option<RegexConstraint>,
}

#[derive(Debug, Clone)]
struct RegexConstraint {
    regex: Regex,
    inverted: bool,
}

/// The search criteria of a configuration with its typed variables replaced by identifiers with
/// the typed variable prefix, the way `PatternCompiler` hands them to the profile.
#[derive(Debug, Clone)]
pub struct SearchCriteria {
    text: String,
    constraints: Vec<VariableConstraint>,
}

fn is_identifier_part(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

fn malformed(message: impl Into<String>) -> CriteriaError {
    CriteriaError::Malformed(message.into())
}

/// A whole-text, case-insensitive regular expression, `RegExpPredicate` of a search that is not
/// case sensitive.
fn compile_regex(text: &str, inverted: bool) -> Result<RegexConstraint, CriteriaError> {
    let regex = RegexBuilder::new(&format!("^(?:{text})$"))
        .case_insensitive(true)
        .build()
        .map_err(|error| malformed(format!("invalid regular expression `{text}`: {error}")))?;
    Ok(RegexConstraint { regex, inverted })
}

/// Parses the characters of a search pattern after the name of a typed variable.
struct CriteriaParser<'a> {
    chars: &'a [char],
    pos: usize,
}

impl CriteriaParser<'_> {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn eat(&mut self, c: char) -> bool {
        let eaten = self.peek() == Some(c);
        if eaten {
            self.pos += 1;
        }
        eaten
    }

    fn skip_whitespace(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.pos += 1;
        }
    }

    fn number(&mut self) -> Option<usize> {
        let start = self.pos;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.pos += 1;
        }
        let digits: String = self.chars[start..self.pos].iter().collect();
        digits.parse().ok()
    }

    /// `{n}`, `{n,}`, `{,m}` or `{n,m}` after the opening brace.
    fn count_range(&mut self) -> Result<(usize, usize), CriteriaError> {
        let min = self.number();
        let max = if self.eat(',') {
            self.number().unwrap_or(usize::MAX)
        } else {
            min.ok_or_else(|| malformed("number expected in the count of a typed variable"))?
        };
        if !self.eat('}') {
            return Err(malformed("`}` expected in the count of a typed variable"));
        }
        let min = min.unwrap_or(0);
        if min > max {
            return Err(malformed(
                "the minimum count of a typed variable exceeds its maximum",
            ));
        }
        Ok((min, max))
    }

    /// The argument of a condition after its opening parenthesis, up to the matching closing one.
    fn argument(&mut self) -> Result<String, CriteriaError> {
        let start = self.pos;
        let mut depth = 0usize;
        while let Some(c) = self.peek() {
            match c {
                '\\' => self.pos += 1,
                '(' => depth += 1,
                ')' if depth == 0 => {
                    let argument: String = self.chars[start..self.pos].iter().collect();
                    self.pos += 1;
                    return Ok(argument.trim().to_owned());
                }
                ')' => depth -= 1,
                _ => {}
            }
            self.pos += 1;
        }
        Err(malformed("`)` expected after the argument of a constraint"))
    }

    /// `[condition && ...]` after the opening bracket.
    fn conditions(&mut self, constraint: &mut VariableConstraint) -> Result<(), CriteriaError> {
        loop {
            self.skip_whitespace();
            let inverted = self.eat('!');
            let start = self.pos;
            while self.peek().is_some_and(is_identifier_part) {
                self.pos += 1;
            }
            let name: String = self.chars[start..self.pos].iter().collect();
            self.skip_whitespace();
            if !self.eat('(') {
                return Err(malformed(format!("`(` expected after `{name}`")));
            }
            let argument = self.argument()?;
            match name.as_str() {
                "regex" => constraint.regex = Some(compile_regex(&argument, inverted)?),
                _ => {
                    return Err(CriteriaError::Unsupported(format!(
                        "the `{name}` constraint of structural search is not supported"
                    )));
                }
            }
            self.skip_whitespace();
            if self.eat(']') {
                return Ok(());
            }
            if !(self.eat('&') && self.eat('&')) {
                return Err(malformed("`&&` or `]` expected after a constraint"));
            }
        }
    }

    /// The short form of a regular expression constraint, `'_name:regex`.
    fn short_regex(&mut self, constraint: &mut VariableConstraint) -> Result<(), CriteriaError> {
        let inverted = self.eat('!');
        let start = self.pos;
        while self.peek().is_some_and(|c| !c.is_whitespace()) {
            self.pos += 1;
        }
        if start == self.pos {
            return Err(malformed("a regular expression expected after `:`"));
        }
        let text: String = self.chars[start..self.pos].iter().collect();
        constraint.regex = Some(compile_regex(&text, inverted)?);
        Ok(())
    }
}

/// `StringToConstraintsTransformer.transformCriteria` followed by the substitution of the typed
/// variables of `PatternCompiler`: `'name` is a typed variable, `'_` an anonymous one, `\`
/// escapes the next character, a variable may be followed by a count (`?`, `*`, `+` or `{n,m}`)
/// and by constraints (`:[regex( ... )]` or `:regex`).
pub fn transform_criteria(criteria: &str) -> Result<SearchCriteria, CriteriaError> {
    let chars: Vec<char> = criteria.chars().collect();
    let mut parser = CriteriaParser {
        chars: &chars,
        pos: 0,
    };
    let mut text = String::with_capacity(criteria.len());
    let mut constraints: Vec<VariableConstraint> = Vec::new();
    let mut anonymous = 0;
    while let Some(c) = parser.peek() {
        parser.pos += 1;
        if c == '\\' {
            if let Some(escaped) = parser.peek() {
                text.push(escaped);
                parser.pos += 1;
            } else {
                text.push(c);
            }
            continue;
        }
        if c != '\'' {
            text.push(c);
            continue;
        }
        let start = parser.pos;
        while parser.peek().is_some_and(is_identifier_part) {
            parser.pos += 1;
        }
        let mut name: String = chars[start..parser.pos].iter().collect();
        if name.is_empty() {
            return Err(malformed("typed variable name expected after `'`"));
        }
        if name == "_" {
            anonymous += 1;
            name = format!("__{anonymous}");
        }
        let index = match constraints.iter().position(|it| it.name == name) {
            Some(index) => index,
            None => {
                constraints.push(VariableConstraint {
                    name: name.clone(),
                    min_count: 1,
                    max_count: 1,
                    regex: None,
                });
                constraints.len() - 1
            }
        };
        let constraint = &mut constraints[index];
        let counts = match parser.peek() {
            Some('?') => Some((0, 1)),
            Some('*') => Some((0, usize::MAX)),
            Some('+') => Some((1, usize::MAX)),
            _ => None,
        };
        if let Some((min, max)) = counts {
            parser.pos += 1;
            (constraint.min_count, constraint.max_count) = (min, max);
        } else if parser.eat('{') {
            (constraint.min_count, constraint.max_count) = parser.count_range()?;
        }
        if parser.eat(':') {
            if parser.eat('[') {
                parser.conditions(constraint)?;
            } else {
                parser.short_regex(constraint)?;
            }
        }
        text.push_str(RsStructuralSearchProfile::TYPED_VAR_PREFIX);
        text.push_str(&name);
    }
    Ok(SearchCriteria { text, constraints })
}

/// A search template of the inspection, `SearchConfiguration`.
#[derive(Debug, Clone)]
pub struct SearchConfiguration {
    pub name: String,
    pub criteria: SearchCriteria,
}

/// `SSBasedInspection` with its search templates.
#[derive(Debug, Clone, Default)]
pub struct SsBasedInspection {
    pub configurations: Vec<SearchConfiguration>,
}

impl SsBasedInspection {
    pub const SHORT_NAME: &str = "SSBasedInspection";

    pub const fn new() -> SsBasedInspection {
        SsBasedInspection {
            configurations: Vec::new(),
        }
    }
}

impl LocalInspection for SsBasedInspection {
    fn short_name(&self) -> &'static str {
        Self::SHORT_NAME
    }

    fn display_name(&self) -> String {
        "Structural search inspection".to_owned()
    }

    fn is_syntax_only(&self) -> bool {
        true
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        let Some(root) = element.as_node().filter(|node| node.parent().is_none()) else {
            return;
        };
        let profile = RsStructuralSearchProfile;
        if !profile.is_my_language(RsLanguage::ID) {
            return;
        }
        for configuration in &self.configurations {
            let Some(pattern) = Pattern::compile(db, &profile, &configuration.criteria) else {
                continue;
            };
            for range in pattern.find_matches(root) {
                holder.holder.register_problem(ProblemDescriptor::new(
                    range,
                    configuration.name.clone(),
                    ProblemHighlightType::GenericErrorOrWarning,
                    Vec::new(),
                ));
            }
        }
    }
}

/// The handler of a typed variable, `SubstitutionHandler`: its constraints and what it matched
/// so far.
struct TypedVar {
    name: String,
    min_count: usize,
    max_count: usize,
    regex: Option<RegexConstraint>,
    /// The text a variable occurring exactly once has matched.
    bound: Mutex<Option<String>>,
    /// The elements a variable with a maximum count of zero would have matched.
    total_matched_occurs: AtomicUsize,
}

fn text_equals(left: &str, right: &str) -> bool {
    left.to_lowercase() == right.to_lowercase()
}

impl TypedVar {
    fn is_single(&self) -> bool {
        self.min_count == 1 && self.max_count == 1
    }

    fn bind(&self, element: &SyntaxElement) {
        if self.is_single() {
            self.bound.lock().get_or_insert_with(|| element.text());
        }
    }
}

impl SubstitutionHandler for TypedVar {
    fn validate(&self, element: &SyntaxElement, _match_context: &dyn MatchContext) -> bool {
        let text = element.text();
        if let Some(constraint) = &self.regex
            && constraint.regex.is_match(&text) == constraint.inverted
        {
            return false;
        }
        if self.max_count == 0 {
            self.total_matched_occurs.fetch_add(1, Ordering::Relaxed);
            return false;
        }
        if self.is_single()
            && let Some(bound) = &*self.bound.lock()
        {
            return text_equals(bound, &text);
        }
        true
    }
}

/// A compiled search pattern: the pattern tree built by the profile, with the handlers the
/// profile's compiled pattern assigns to its elements and the typed variables among them.
struct Pattern {
    compiled: RsCompiledPattern,
    nodes: Vec<SyntaxNode>,
    variables: Vec<Arc<TypedVar>>,
    handlers: FxHashMap<SyntaxElement, Arc<TypedVar>>,
}

impl CompiledPattern for Pattern {
    fn strategy(&self) -> &dyn MatchingStrategy {
        self.compiled.strategy()
    }

    fn nodes(&self) -> &[SyntaxNode] {
        &self.nodes
    }

    fn handler(&self, element: &SyntaxElement) -> MatchingHandler {
        self.compiled.handler(element)
    }

    fn set_handler(&mut self, element: &SyntaxElement, handler: MatchingHandler) {
        self.compiled.set_handler(element, handler);
    }

    fn typed_var_prefixes(&self) -> &'static [&'static str] {
        self.compiled.typed_var_prefixes()
    }

    fn is_typed_var(&self, str: &str) -> bool {
        self.compiled.is_typed_var(str)
    }

    fn typed_var_string(&self, element: &SyntaxElement) -> String {
        self.compiled.typed_var_string(element)
    }
}

impl MatchContext for Pattern {
    fn pattern(&self) -> &dyn CompiledPattern {
        self
    }
}

/// `GlobalCompilingVisitor.handle`: the elements standing for a typed variable get its
/// substitution handler.
struct CompilingVisitor<'p> {
    pattern: &'p mut Pattern,
    profile: &'p RsStructuralSearchProfile,
}

impl GlobalCompilingVisitor for CompilingVisitor<'_> {
    fn pattern(&mut self) -> &mut dyn CompiledPattern {
        self.pattern
    }

    fn handle(&mut self, element: &SyntaxElement) {
        let is_candidate =
            matches!(element, SyntaxElement::Node(_)) || self.profile.is_identifier(Some(element));
        if !is_candidate
            || element.text_range().is_empty()
            || self.pattern.handlers.contains_key(element)
        {
            return;
        }
        let name = self.pattern.typed_var_string(element);
        if !self.pattern.is_typed_var(&name) {
            return;
        }
        let Some(variable) = self
            .pattern
            .variables
            .iter()
            .find(|it| it.name == name)
            .cloned()
        else {
            return;
        };
        self.pattern.set_handler(
            element,
            MatchingHandler::Substitution(variable.clone() as Arc<dyn SubstitutionHandler>),
        );
        self.pattern.handlers.insert(element.clone(), variable);
    }
}

impl Pattern {
    /// `PatternCompiler.compilePattern`, `None` when the criteria give no pattern tree.
    fn compile(
        db: &RoverDb,
        profile: &RsStructuralSearchProfile,
        criteria: &SearchCriteria,
    ) -> Option<Pattern> {
        let nodes = profile.create_pattern_tree(
            db,
            &criteria.text,
            PatternTreeContext::Block,
            profile.default_file_type(None)?,
            RsLanguage::ID,
            None,
            false,
        );
        if nodes.is_empty() {
            return None;
        }
        let variables = criteria
            .constraints
            .iter()
            .map(|constraint| {
                Arc::new(TypedVar {
                    name: format!(
                        "{}{}",
                        RsStructuralSearchProfile::TYPED_VAR_PREFIX,
                        constraint.name
                    ),
                    min_count: constraint.min_count,
                    max_count: constraint.max_count,
                    regex: constraint.regex.clone(),
                    bound: Mutex::new(None),
                    total_matched_occurs: AtomicUsize::new(0),
                })
            })
            .collect();
        let mut pattern = Pattern {
            compiled: profile.create_compiled_pattern(),
            nodes: nodes.clone(),
            variables,
            handlers: FxHashMap::default(),
        };
        profile.compile(
            &nodes,
            &mut CompilingVisitor {
                pattern: &mut pattern,
                profile,
            },
        );
        Some(pattern)
    }

    fn variable(&self, element: &SyntaxElement) -> Option<Arc<TypedVar>> {
        self.handlers.get(element).cloned()
    }

    fn bindings(&self) -> Vec<Option<String>> {
        self.variables
            .iter()
            .map(|it| it.bound.lock().clone())
            .collect()
    }

    fn restore_bindings(&self, bindings: Vec<Option<String>>) {
        for (variable, bound) in self.variables.iter().zip(bindings) {
            *variable.bound.lock() = bound;
        }
    }

    /// The ranges of the matches of the pattern among the elements of `root`, `MatcherImpl`.
    fn find_matches(&self, root: &SyntaxNode) -> Vec<TextRange> {
        let mut matches = Vec::new();
        for candidate in root.descendants() {
            let element = SyntaxElement::Node(candidate.clone());
            if !self.strategy().continue_matching(Some(&element)) {
                continue;
            }
            self.restore_bindings(vec![None; self.variables.len()]);
            let mut trees = vec![element.clone()];
            if self.nodes.len() > 1 {
                trees.extend(
                    std::iter::successors(candidate.next_sibling(), SyntaxNode::next_sibling)
                        .map(SyntaxElement::Node),
                );
            }
            let mut matcher = Matcher {
                pattern: self,
                element,
                result: true,
            };
            let patterns: Vec<SyntaxElement> = self
                .nodes
                .iter()
                .cloned()
                .map(SyntaxElement::Node)
                .collect();
            if let Some(count) = matcher.sequence(&patterns, &trees, false)
                && count > 0
            {
                let range = trees[..count]
                    .iter()
                    .map(SyntaxElement::text_range)
                    .reduce(TextRange::cover)
                    .expect("invariant: a match has an element");
                matches.push(range);
            }
        }
        matches
    }
}

/// `GlobalMatchingVisitor`: matches pattern elements with tree elements through the profile's
/// matching visitor.
struct Matcher<'p> {
    pattern: &'p Pattern,
    element: SyntaxElement,
    result: bool,
}

impl Matcher<'_> {
    /// `SubstitutionHandler.match` and `handle`: the tree element matches the pattern element of
    /// the typed variable and its constraints, and becomes the value of a variable occurring
    /// once.
    fn handle(
        &mut self,
        variable: &TypedVar,
        template: &SyntaxElement,
        tree: &SyntaxElement,
    ) -> bool {
        let matched =
            self.match_(Some(template), Some(tree)) && variable.validate(tree, self.pattern);
        if matched {
            variable.bind(tree);
        }
        matched
    }

    /// Matches `patterns` one after another with the first elements of `trees`, typed variables
    /// taking as many elements as their counts allow (greedily). All of `trees` must be matched
    /// if `whole`. Returns the number of matched tree elements.
    fn sequence(
        &mut self,
        patterns: &[SyntaxElement],
        trees: &[SyntaxElement],
        whole: bool,
    ) -> Option<usize> {
        let Some((template, rest)) = patterns.split_first() else {
            return (!whole || trees.is_empty()).then_some(0);
        };
        match self.pattern.variable(template) {
            Some(variable) => {
                let max_count = variable.max_count.min(trees.len());
                if variable.min_count > max_count {
                    return None;
                }
                for count in (variable.min_count..=max_count).rev() {
                    let bindings = self.pattern.bindings();
                    if trees[..count]
                        .iter()
                        .all(|tree| self.handle(&variable, template, tree))
                        && let Some(matched) = self.sequence(rest, &trees[count..], whole)
                    {
                        return Some(count + matched);
                    }
                    self.pattern.restore_bindings(bindings);
                }
                None
            }
            None => {
                let (tree, trees) = trees.split_first()?;
                let bindings = self.pattern.bindings();
                if self.match_(Some(template), Some(tree))
                    && let Some(matched) = self.sequence(rest, trees, whole)
                {
                    return Some(matched + 1);
                }
                self.pattern.restore_bindings(bindings);
                None
            }
        }
    }

    /// Assigns distinct elements of `trees` to the `plain` pattern elements, then lets the typed
    /// variables take the elements left.
    fn assign_in_any_order(
        &mut self,
        plain: &[SyntaxElement],
        variables: &[(Arc<TypedVar>, SyntaxElement)],
        trees: &[SyntaxElement],
        used: &mut [bool],
    ) -> bool {
        let Some((template, rest)) = plain.split_first() else {
            return self.assign_variables(variables, trees, used);
        };
        for index in 0..trees.len() {
            if used[index] {
                continue;
            }
            let bindings = self.pattern.bindings();
            if self.match_(Some(template), Some(&trees[index])) {
                used[index] = true;
                if self.assign_in_any_order(rest, variables, trees, used) {
                    return true;
                }
                used[index] = false;
            }
            self.pattern.restore_bindings(bindings);
        }
        false
    }

    /// Every typed variable takes the elements left that it matches, up to its maximum count. A
    /// variable with a maximum count of zero fails if it would match any of them.
    fn assign_variables(
        &mut self,
        variables: &[(Arc<TypedVar>, SyntaxElement)],
        trees: &[SyntaxElement],
        used: &mut [bool],
    ) -> bool {
        let bindings = self.pattern.bindings();
        let used_before = used.to_vec();
        for (variable, template) in variables {
            variable.total_matched_occurs.store(0, Ordering::Relaxed);
            let mut matched = 0;
            for (index, tree) in trees.iter().enumerate() {
                if variable.max_count > 0 && matched == variable.max_count {
                    break;
                }
                if !used[index] && self.handle(variable, template, tree) {
                    used[index] = true;
                    matched += 1;
                }
            }
            if matched < variable.min_count
                || variable.total_matched_occurs.load(Ordering::Relaxed) > 0
            {
                self.pattern.restore_bindings(bindings);
                used.copy_from_slice(&used_before);
                return false;
            }
        }
        true
    }
}

fn present(elements: &[Option<SyntaxElement>]) -> Vec<SyntaxElement> {
    elements.iter().flatten().cloned().collect()
}

impl GlobalMatchingVisitor for Matcher<'_> {
    fn match_context(&self) -> &dyn MatchContext {
        self.pattern
    }

    fn element(&self) -> SyntaxElement {
        self.element.clone()
    }

    fn set_result(&mut self, result: bool) {
        self.result = result;
    }

    fn match_text(&self, template_element: &SyntaxElement, tree_element: &SyntaxElement) -> bool {
        text_equals(&template_element.text(), &tree_element.text())
    }

    fn match_(
        &mut self,
        template_element: Option<&SyntaxElement>,
        tree_element: Option<&SyntaxElement>,
    ) -> bool {
        let Some(template_element) = template_element else {
            return true;
        };
        let Some(tree_element) = tree_element else {
            return false;
        };
        if template_element == tree_element {
            return true;
        }
        let previous = std::mem::replace(&mut self.element, tree_element.clone());
        if let SyntaxElement::Node(template) = template_element {
            RsStructuralSearchProfile
                .create_matching_visitor(self)
                .visit_element(template);
        }
        self.element = previous;
        self.result
    }

    fn match_sequentially(
        &mut self,
        template_elements: &[Option<SyntaxElement>],
        tree_elements: &[Option<SyntaxElement>],
    ) -> bool {
        self.sequence(&present(template_elements), &present(tree_elements), true)
            .is_some()
    }

    fn match_in_any_order(
        &mut self,
        template_elements: &[Option<SyntaxElement>],
        tree_elements: &[Option<SyntaxElement>],
    ) -> bool {
        let templates = present(template_elements);
        if templates.is_empty() {
            return true;
        }
        let trees = present(tree_elements);
        let (variables, plain): (Vec<_>, Vec<_>) = templates
            .into_iter()
            .map(|template| (self.pattern.variable(&template), template))
            .partition(|(variable, _)| variable.is_some());
        let variables: Vec<(Arc<TypedVar>, SyntaxElement)> = variables
            .into_iter()
            .filter_map(|(variable, template)| Some((variable?, template)))
            .collect();
        let plain: Vec<SyntaxElement> = plain.into_iter().map(|(_, template)| template).collect();
        let mut used = vec![false; trees.len()];
        self.assign_in_any_order(&plain, &variables, &trees, &mut used)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_variables_with_counts_and_constraints() {
        let criteria = transform_criteria(r"struct '_<'_:[regex( \w{2,3} )]>('_{1,2}, \'a)")
            .expect("valid criteria");
        assert_eq!(criteria.text, "struct _______1<_______2>(_______3, 'a)");
        let counts: Vec<_> = criteria
            .constraints
            .iter()
            .map(|it| {
                (
                    it.name.as_str(),
                    it.min_count,
                    it.max_count,
                    it.regex.is_some(),
                )
            })
            .collect();
        assert_eq!(
            counts,
            [
                ("__1", 1, 1, false),
                ("__2", 1, 1, true),
                ("__3", 1, 2, false)
            ]
        );
        let regex = &criteria.constraints[1]
            .regex
            .as_ref()
            .expect("a regex")
            .regex;
        assert!(regex.is_match("T1"));
        assert!(!regex.is_match("T"));
    }

    #[test]
    fn escaped_colon_is_not_a_constraint() {
        let criteria = transform_criteria(r"'_\: u32").expect("valid criteria");
        assert_eq!(criteria.text, "_______1: u32");
    }

    #[test]
    fn unsupported_constraint() {
        assert!(matches!(
            transform_criteria("'_x:[exprtype( u32 )]"),
            Err(CriteriaError::Unsupported(_))
        ));
    }
}
