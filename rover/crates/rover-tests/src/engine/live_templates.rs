//! Live templates expanded by Tab, the way `TemplateManagerImpl` finds the template whose key
//! precedes the caret and `TemplateState` inserts it: variable values, indentation,
//! reformatting and the tab stops of the running template.

use std::sync::LazyLock;

use rover_base::text::{TextRange, TextSize};
use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::psi::rs_file::{RsFile, RsFileBase};
use rover_db::RoverDb;
use rover_ide::formatter::code_style_manager::adjust_line_indent;
use rover_ide::framework::{
    Editor, InlineTemplate, RangeMarker, RangeMarkerId, TemplateExpression, TemplateSegment,
    find_element_at,
};
use rover_ide::template::macros::{
    Expression, ExpressionContext, Macro, RsCollectionElementNameMacro, RsSuggestIndexNameMacro,
    TextResult,
};
use rover_ide::template::{RsContextType, TemplateActionContext};
use rover_syntax::generated::SyntaxKind;
use rover_syntax::text_edit::TextEdit;
use rover_test_harness::hooks::{HookError, HookResult};
use rover_test_harness::xml::{XmlElement, element_from_xml_string};
use rustc_hash::FxHashMap;
use smol_str::{SmolStr, format_smolstr};

use super::editing::reformat;

fn failed(message: impl std::fmt::Display) -> HookError {
    HookError::Failed(message.to_string())
}

fn edit_failed(error: impl std::fmt::Display) -> HookError {
    failed(format!("cannot edit the document: {error}"))
}

fn commit(db: &RoverDb, editor: &mut Editor) -> HookResult<()> {
    editor
        .commit(db)
        .map(drop)
        .map_err(|error| failed(format!("cannot commit the editor: {error}")))
}

/// `CompletionUtil.DUMMY_IDENTIFIER_TRIMMED`.
const DUMMY_IDENTIFIER: &str = "IntellijIdeaRulezzz";

/// The text `InteractiveTemplateStateProcessor` keeps the indentation of a blank `$END$` line
/// with while the template is reformatted.
const NEW_LINE_INDENT_MARKER: &str = "xxx";

const END: &str = "END";
const SELECTION: &str = "SELECTION";
const SELECTION_START: &str = "SELECTION_START";
const SELECTION_END: &str = "SELECTION_END";

/// The `defaultLiveTemplates` of `rust-core.xml`, in registration order.
const DEFAULT_LIVE_TEMPLATES: [&str; 4] = [
    include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../rover-base/resources/org/rust/ide/liveTemplates/iterations.xml"
    )),
    include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../rover-base/resources/org/rust/ide/liveTemplates/output.xml"
    )),
    include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../rover-base/resources/org/rust/ide/liveTemplates/test.xml"
    )),
    include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../rover-base/resources/org/rust/ide/liveTemplates/other.xml"
    )),
];

static TEMPLATES: LazyLock<Vec<LiveTemplate>> = LazyLock::new(|| {
    DEFAULT_LIVE_TEMPLATES
        .iter()
        .flat_map(|xml| {
            element_from_xml_string(xml)
                .children_named("template")
                .map(LiveTemplate::read)
                .collect::<Vec<_>>()
        })
        .collect()
});

/// `MacroFactory.getMacros(name)` for the macros of the Rust plugin.
fn find_macro(name: &str) -> Option<&'static (dyn Macro + Sync)> {
    [
        &RsCollectionElementNameMacro as &'static (dyn Macro + Sync),
        &RsSuggestIndexNameMacro,
    ]
    .into_iter()
    .find(|it| it.name() == name)
}

/// A variable expression of a template, the node `MacroParser` builds.
#[derive(Clone)]
enum Expr {
    Constant(String),
    Empty,
    Variable(SmolStr, Option<Box<Expr>>),
    MacroCall(&'static (dyn Macro + Sync), Vec<Expr>),
}

/// The current values of the template variables, the text of their first segments.
type Values = FxHashMap<SmolStr, String>;

impl Expr {
    /// `MacroParser.parse`.
    fn parse(text: &str) -> Expr {
        if text.is_empty() {
            return Expr::Constant(String::new());
        }
        MacroParser {
            tokens: lex_macro(text),
            position: 0,
        }
        .parse_macro()
    }

    fn calculate(
        &self,
        values: &Values,
        context: &TemplateExpressionContext<'_>,
    ) -> Option<String> {
        match self {
            Expr::Constant(text) => Some(text.clone()),
            Expr::Empty => None,
            Expr::Variable(name, initial) => values.get(name).cloned().or_else(|| {
                initial
                    .as_ref()
                    .and_then(|it| it.calculate(values, context))
            }),
            Expr::MacroCall(m, params) => {
                let params: Vec<Param<'_>> =
                    params.iter().map(|expr| Param { expr, values }).collect();
                let params: Vec<&dyn Expression> =
                    params.iter().map(|it| it as &dyn Expression).collect();
                m.calculate_result(&params, context).map(|it| it.0)
            }
        }
    }

    /// `MacroCallNode.getMacro().getDefaultValue()` for the text that stands in for an empty
    /// variable while the template is reformatted.
    fn empty_marker(&self) -> &str {
        match self {
            Expr::MacroCall(m, _) => m.default_value(),
            _ => "a",
        }
    }
}

struct Param<'a> {
    expr: &'a Expr,
    values: &'a Values,
}

impl Expression for Param<'_> {
    fn calculate_result(&self, context: &dyn ExpressionContext) -> Option<TextResult> {
        let context = TemplateExpressionContext {
            db: context.db(),
            element: context.psi_element_at_start_offset(),
        };
        self.expr.calculate(self.values, &context).map(TextResult)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum MacroToken {
    Identifier(String),
    String(String),
    LParen,
    RParen,
    Comma,
    Eq,
    Bad,
}

/// `MacroLexer`, without the whitespace it skips anyway.
fn lex_macro(text: &str) -> Vec<MacroToken> {
    let mut tokens = Vec::new();
    let mut chars = text.char_indices().peekable();
    while let Some((start, c)) = chars.next() {
        let token = match c {
            c if c.is_whitespace() => continue,
            '(' => MacroToken::LParen,
            ')' => MacroToken::RParen,
            ',' => MacroToken::Comma,
            '=' => MacroToken::Eq,
            '"' => {
                let mut end = text.len();
                while let Some((i, c)) = chars.next() {
                    match c {
                        '\\' => {
                            chars.next();
                        }
                        '"' => {
                            end = i + 1;
                            break;
                        }
                        _ => {}
                    }
                }
                MacroToken::String(text[start..end].to_owned())
            }
            c if is_java_identifier_start(c) => {
                let mut end = start + c.len_utf8();
                while let Some(&(i, c)) = chars.peek() {
                    if !is_java_identifier_part(c) {
                        break;
                    }
                    end = i + c.len_utf8();
                    chars.next();
                }
                MacroToken::Identifier(text[start..end].to_owned())
            }
            _ => MacroToken::Bad,
        };
        tokens.push(token);
    }
    tokens
}

struct MacroParser {
    tokens: Vec<MacroToken>,
    position: usize,
}

impl MacroParser {
    fn peek(&self) -> Option<&MacroToken> {
        self.tokens.get(self.position)
    }

    fn advance(&mut self) {
        self.position += 1;
    }

    fn parse_macro(&mut self) -> Expr {
        let Some(token) = self.peek().cloned() else {
            return Expr::Constant(String::new());
        };
        self.advance();
        let name = match token {
            MacroToken::String(literal) => return Expr::Constant(parse_string_literal(&literal)),
            MacroToken::Identifier(name) => name,
            _ => return Expr::Constant(String::new()),
        };
        let Some(m) = find_macro(&name) else {
            return self.parse_variable(name);
        };
        let mut params = Vec::new();
        if self.peek() == Some(&MacroToken::LParen) {
            self.advance();
            if self.peek() != Some(&MacroToken::RParen) {
                while self.peek().is_some() {
                    params.push(self.parse_macro());
                    if self.peek() == Some(&MacroToken::Comma) {
                        self.advance();
                    } else {
                        break;
                    }
                }
            }
            self.advance();
        }
        Expr::MacroCall(m, params)
    }

    fn parse_variable(&mut self, name: String) -> Expr {
        match self.peek() {
            None if name == END => Expr::Empty,
            Some(MacroToken::Eq) => {
                self.advance();
                let initial = self.parse_macro();
                Expr::Variable(name.into(), Some(Box::new(initial)))
            }
            _ => Expr::Variable(name.into(), None),
        }
    }
}

/// `MacroParser.parseStringLiteral`.
fn parse_string_literal(token: &str) -> String {
    let inner = token
        .strip_prefix('"')
        .map(|it| it.strip_suffix('"').unwrap_or(it))
        .unwrap_or_default();
    let mut result = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            result.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => result.push('\n'),
            Some('t') => result.push('\t'),
            Some('f') => result.push('\u{c}'),
            Some(other) => result.push(other),
            None => {}
        }
    }
    result
}

struct Variable {
    name: SmolStr,
    expression: Expr,
    default_value: Expr,
    always_stop_at: bool,
}

/// A template of `TemplateSettings`, IntelliJ's `TemplateImpl` with its segments parsed.
struct LiveTemplate {
    key: String,
    /// The text inserted by the template, without the variables.
    text: String,
    /// The variable occurrences with their offsets in `text`.
    segments: Vec<(SmolStr, usize)>,
    variables: Vec<Variable>,
    to_reformat: bool,
    /// The explicitly set context types, `TemplateContext`.
    context: FxHashMap<String, bool>,
}

impl LiveTemplate {
    /// `TemplateSettings.readTemplateFromElement`.
    fn read(element: &XmlElement) -> LiveTemplate {
        let (text, segments) = parse_segments(element.attribute("value").unwrap_or_default());
        let variables = element
            .children_named("variable")
            .map(|variable| Variable {
                name: variable.attribute("name").unwrap_or_default().into(),
                expression: Expr::parse(variable.attribute("expression").unwrap_or_default()),
                default_value: Expr::parse(variable.attribute("defaultValue").unwrap_or_default()),
                always_stop_at: variable.attribute("alwaysStopAt") == Some("true"),
            })
            .collect();
        let context = element
            .children_named("context")
            .flat_map(|context| context.children_named("option"))
            .filter_map(|option| {
                Some((
                    option.attribute("name")?.to_owned(),
                    option.attribute("value")? == "true",
                ))
            })
            .collect();
        LiveTemplate {
            key: element.attribute("name").unwrap_or_default().to_owned(),
            text,
            segments,
            variables,
            to_reformat: element.attribute("toReformat") == Some("true"),
            context,
        }
    }

    fn has_argument(&self) -> bool {
        self.segments.iter().any(|(name, _)| name == "ARG")
    }

    /// `TemplateContext.isEnabled`: the own value of `context_id`, else that of its base.
    fn is_enabled(&self, context_id: &str) -> bool {
        match self.context.get(context_id) {
            Some(&enabled) => enabled,
            None => context_type(context_id)
                .and_then(|it| it.base_context_id())
                .is_some_and(|base| base != context_id && self.is_enabled(base)),
        }
    }

    fn segment(&self, name: &str) -> Option<usize> {
        self.segments.iter().position(|(it, _)| it == name)
    }

    /// `TemplateState.getFinalSegmentNumber` without a selection before the template.
    fn final_segment(&self) -> Option<usize> {
        self.segment(END).or_else(|| self.segment(SELECTION))
    }
}

/// `TemplateBase.parseSegments`: the text without the `$VARIABLE$` occurrences, whose offsets
/// are returned with their names; `$$` stands for `$`.
fn parse_segments(raw: &str) -> (String, Vec<(SmolStr, usize)>) {
    let mut text = String::with_capacity(raw.len());
    let mut segments = Vec::new();
    let mut rest = raw;
    while let Some(c) = rest.chars().next() {
        if c == '$' {
            if let Some(tail) = rest.strip_prefix("$$") {
                text.push('$');
                rest = tail;
                continue;
            }
            let name_len = rest[1..]
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .unwrap_or(rest.len() - 1);
            if name_len > 0 && rest[1 + name_len..].starts_with('$') {
                segments.push((SmolStr::new(&rest[1..1 + name_len]), text.len()));
                rest = &rest[name_len + 2..];
                continue;
            }
        }
        text.push(c);
        rest = &rest[c.len_utf8()..];
    }
    (text, segments)
}

fn context_type(id: &str) -> Option<RsContextType> {
    RsContextType::ALL
        .into_iter()
        .find(|it| it.context_id() == id)
}

/// The base context types of `context_type`, nearest first.
fn bases(context_type: RsContextType) -> Vec<RsContextType> {
    std::iter::successors(Some(context_type), |it| {
        it.base_context_id().and_then(self::context_type)
    })
    .skip(1)
    .collect()
}

/// `TemplateManagerImpl.getApplicableContextTypes`: the context types at `offset` of `file`,
/// without those that are bases of other applicable ones.
fn applicable_context_types(
    db: &RoverDb,
    file: RsFileBase,
    offset: TextSize,
) -> Vec<RsContextType> {
    let context = TemplateActionContext {
        file,
        start_offset: offset,
    };
    let types: Vec<RsContextType> = RsContextType::ALL
        .into_iter()
        .filter(|it| it.is_in_context(db, &context))
        .collect();
    types
        .iter()
        .copied()
        .filter(|it| !types.iter().any(|other| bases(*other).contains(it)))
        .collect()
}

/// `Character.isJavaIdentifierStart`.
fn is_java_identifier_start(c: char) -> bool {
    c.is_alphabetic() || c == '_' || c == '$'
}

/// `Character.isJavaIdentifierPart`.
fn is_java_identifier_part(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

/// `TemplateManagerImpl.findMatchingTemplates(text, caretOffset, TAB, settings, false)`: the
/// templates without an argument whose key is the longest word before the caret matching any.
fn find_matching_templates(text: &str, caret: usize) -> Vec<&'static LiveTemplate> {
    let max_key_len = TEMPLATES
        .iter()
        .map(|it| it.key.chars().count())
        .max()
        .unwrap_or(0);
    let before = &text[..caret];
    let starts: Vec<usize> = before
        .char_indices()
        .rev()
        .take(max_key_len)
        .map(|(i, _)| i)
        .collect();
    for &word_start in starts.iter().rev() {
        let key = &before[word_start..];
        let first = key.chars().next().expect("the key is not empty");
        if is_java_identifier_start(first)
            && before[..word_start]
                .chars()
                .next_back()
                .is_some_and(is_java_identifier_part)
        {
            continue;
        }
        let candidates: Vec<_> = TEMPLATES
            .iter()
            .filter(|it| it.key == key && !it.has_argument())
            .collect();
        if !candidates.is_empty() {
            return candidates;
        }
    }
    Vec::new()
}

/// What Tab does at the caret, `TemplateManagerImpl.prepareTemplate`.
enum Expansion {
    Postfix,
    Live(&'static LiveTemplate),
}

fn prepare(db: &RoverDb, editor: &Editor) -> HookResult<Option<Expansion>> {
    if editor.has_selection() {
        return Ok(None);
    }
    let Some(file) = RsFile::from_file_id(db, editor.file_id()) else {
        return Ok(None);
    };
    let caret = editor.caret_offset();
    let mut candidates = find_matching_templates(editor.text(), usize::from(caret));
    if !candidates.is_empty() {
        let copy = file
            .copy_with_edit(db, TextEdit::insert(caret, DUMMY_IDENTIFIER.to_owned()))
            .ok_or_else(|| failed("cannot copy the file"))?;
        candidates.retain(|template| {
            let start = caret - TextSize::of(template.key.as_str());
            applicable_context_types(db, RsFileBase::File(copy.clone()), start)
                .into_iter()
                .any(|it| template.is_enabled(it.context_id()))
        });
    }

    if let Some(key) = super::postfix::template_key_at_caret(db, editor)? {
        let offset_before_key = caret - TextSize::of(key.as_str());
        let template_starts_before = candidates
            .iter()
            .any(|it| caret - TextSize::of(it.key.as_str()) < offset_before_key);
        if !template_starts_before {
            return Ok(Some(Expansion::Postfix));
        }
    }

    match candidates[..] {
        [] => Ok(None),
        [template] => Ok(Some(Expansion::Live(template))),
        _ => Err(HookError::Unsupported(format!(
            "choosing between the live templates with key `{}` is not supported",
            candidates[0].key
        ))),
    }
}

/// Whether `ExpandLiveTemplateByTab` is enabled at the caret.
pub fn can_expand_by_tab(db: &RoverDb, editor: &mut Editor) -> HookResult<bool> {
    commit(db, editor)?;
    Ok(prepare(db, editor)?.is_some())
}

/// `TemplateManager.startTemplate(editor, TAB)`: expands the live or postfix template whose
/// key precedes the caret. Returns whether a template was expanded.
pub fn expand_by_tab(db: &RoverDb, editor: &mut Editor) -> HookResult<bool> {
    commit(db, editor)?;
    match prepare(db, editor)? {
        None => Ok(false),
        Some(Expansion::Postfix) => super::postfix::expand_by_tab(db, editor),
        Some(Expansion::Live(template)) => {
            let caret = editor.caret_offset();
            let start = caret - TextSize::of(template.key.as_str());
            editor
                .delete_string(TextRange::new(start, caret))
                .map_err(edit_failed)?;
            editor.move_caret_to_offset(start);
            editor.remove_selection();
            TemplateRun::start(db, editor, template, start)?;
            commit(db, editor)?;
            Ok(true)
        }
    }
}

/// `TemplateState.createExpressionContext`.
struct TemplateExpressionContext<'a> {
    db: &'a RoverDb,
    element: Option<PsiNode<RsNode>>,
}

impl ExpressionContext for TemplateExpressionContext<'_> {
    fn db(&self) -> &RoverDb {
        self.db
    }

    fn psi_element_at_start_offset(&self) -> Option<PsiNode<RsNode>> {
        self.element.clone()
    }
}

/// A template being inserted, IntelliJ's `TemplateState` up to the first tab stop.
struct TemplateRun<'e> {
    editor: &'e mut Editor,
    template: &'static LiveTemplate,
    range: RangeMarkerId,
    segments: Vec<RangeMarkerId>,
}

impl TemplateRun<'_> {
    /// `TemplateState.start` and `processAllExpressions`.
    fn start(
        db: &RoverDb,
        editor: &mut Editor,
        template: &'static LiveTemplate,
        offset: TextSize,
    ) -> HookResult<()> {
        editor
            .insert_string(offset, &template.text)
            .map_err(edit_failed)?;
        let range = editor.add_range_marker(
            RangeMarker::new(TextRange::at(offset, TextSize::of(template.text.as_str())))
                .greedy(true, true),
        );
        let segments = template
            .segments
            .iter()
            .map(|&(_, at)| {
                editor.create_range_marker(TextRange::empty(offset + TextSize::new(at as u32)))
            })
            .collect();
        let mut run = TemplateRun {
            editor,
            template,
            range,
            segments,
        };
        let result = run.process_all_expressions(db);
        for marker in run.segments.iter().copied().chain([run.range]) {
            run.editor.dispose_range_marker(marker);
        }
        result
    }

    fn process_all_expressions(&mut self, db: &RoverDb) -> HookResult<()> {
        self.calc_results(db)?;
        self.calc_results(db)?;
        self.do_reformat(db)?;
        self.run_in_editor(db)
    }

    fn segment_range(&self, index: usize) -> HookResult<TextRange> {
        self.editor
            .marker_range(self.segments[index])
            .ok_or_else(|| failed("a template segment was removed"))
    }

    fn template_range(&self) -> HookResult<TextRange> {
        self.editor
            .marker_range(self.range)
            .ok_or_else(|| failed("the template was removed"))
    }

    fn set_segment(&mut self, index: usize, range: TextRange) {
        self.editor.dispose_range_marker(self.segments[index]);
        self.segments[index] = self.editor.create_range_marker(range);
    }

    /// `TemplateState.replaceString`: replaces the text of a segment; the empty segments after
    /// it at its offset stay after it.
    fn replace_segment(&mut self, index: usize, text: &str) -> HookResult<()> {
        let range = self.segment_range(index)?;
        let following: Vec<usize> = (index + 1..self.segments.len())
            .filter(|&other| {
                self.editor
                    .marker_range(self.segments[other])
                    .is_some_and(|it| it.is_empty() && it.start() == range.start())
            })
            .collect();
        self.editor
            .replace_string(range, text)
            .map_err(edit_failed)?;
        let new_range = TextRange::at(range.start(), TextSize::of(text));
        self.set_segment(index, new_range);
        for other in following {
            self.set_segment(other, TextRange::empty(new_range.end()));
        }
        Ok(())
    }

    fn values(&self) -> Values {
        let mut values = Values::default();
        for (index, (name, _)) in self.template.segments.iter().enumerate() {
            if !values.contains_key(name)
                && let Some(range) = self.editor.marker_range(self.segments[index])
            {
                values.insert(name.clone(), self.editor.text()[range].to_owned());
            }
        }
        values.insert(END.into(), String::new());
        values.insert(SELECTION.into(), String::new());
        values
    }

    fn context_at<'db>(
        &self,
        db: &'db RoverDb,
        offset: TextSize,
    ) -> TemplateExpressionContext<'db> {
        let element = db.rust_syntax(self.editor.file_id()).and_then(|root| {
            let token = find_element_at(&root, offset)?;
            Some(PsiNode::new(RsNode::from(token.parent()?)))
        });
        TemplateExpressionContext { db, element }
    }

    /// `TemplateState.calcResults(false)` before the first variable.
    fn calc_results(&mut self, db: &RoverDb) -> HookResult<()> {
        let template = self.template;
        let mut attempts = (template.variables.len() + 1) * 3;
        loop {
            attempts -= 1;
            let mut changed = false;
            for variable in &template.variables {
                let Some(segment) = template.segment(&variable.name) else {
                    continue;
                };
                commit(db, self.editor)?;
                let values = self.values();
                let old = values.get(&variable.name).cloned().unwrap_or_default();
                let start = self.segment_range(segment)?.start();
                let context = self.context_at(db, start);
                let result = variable
                    .expression
                    .calculate(&values, &context)
                    .filter(|it| !it.is_empty())
                    .or_else(|| variable.default_value.calculate(&values, &context));
                if let Some(result) = result
                    && result != old
                {
                    self.replace_segment(segment, &result)?;
                    changed = true;
                }
            }

            let values = self.values();
            let mut changes = Vec::new();
            for (index, (name, _)) in template.segments.iter().enumerate() {
                if name == END {
                    continue;
                }
                let value = values.get(name).map_or("", String::as_str);
                if self.editor.text()[self.segment_range(index)?] != *value {
                    changes.push((index, value.to_owned()));
                }
            }
            for (index, value) in changes.into_iter().rev() {
                self.replace_segment(index, &value)?;
            }
            if !changed || attempts == 0 {
                return Ok(());
            }
        }
    }

    /// `TemplateState.doReformat`: reformats with placeholders in the empty variables.
    fn do_reformat(&mut self, db: &RoverDb) -> HookResult<()> {
        let template = self.template;
        let mut filled = Vec::new();
        for (index, (name, _)) in template.segments.iter().enumerate() {
            if [END, SELECTION_START, SELECTION_END].contains(&name.as_str())
                || !self.segment_range(index)?.is_empty()
            {
                continue;
            }
            if let Some(variable) = template.variables.iter().find(|it| it.name == *name) {
                filled.push((index, variable.expression.empty_marker()));
            }
        }
        for &(index, marker) in filled.iter().rev() {
            self.replace_segment(index, marker)?;
        }
        self.reformat(db)?;
        for &(index, _) in filled.iter().rev() {
            self.replace_segment(index, "")?;
        }
        Ok(())
    }

    /// `TemplateState.reformat`.
    fn reformat(&mut self, db: &RoverDb) -> HookResult<()> {
        let range = self.template_range()?;
        self.smart_indent(range)?;
        if !self.template.to_reformat {
            return Ok(());
        }
        commit(db, self.editor)?;
        let end_segment = self.template.final_segment();
        let mut indent_marker = None;
        let mut reformat_range = self.template_range()?;
        if let Some(end_segment) = end_segment {
            let end_offset = self.segment_range(end_segment)?.start();
            indent_marker = self.insert_new_line_indent_marker(end_offset)?;
            if indent_marker.is_none()
                && let Some(white_space) = db
                    .rust_syntax(self.editor.file_id())
                    .and_then(|root| find_element_at(&root, end_offset))
                    .filter(|it| it.kind() == SyntaxKind::WHITE_SPACE.raw())
            {
                reformat_range = reformat_range.cover(white_space.text_range());
            }
        }
        reformat(db, self.editor, Some(reformat_range))?;

        if let Some(marker) = indent_marker {
            let marker_range = self.editor.marker_range(marker);
            self.editor.dispose_range_marker(marker);
            if let (Some(marker_range), Some(end_segment)) = (marker_range, end_segment) {
                self.editor
                    .delete_string(marker_range)
                    .map_err(edit_failed)?;
                self.set_segment(end_segment, TextRange::empty(marker_range.start()));
                commit(db, self.editor)?;
            }
        }
        if let Some(end_segment) = end_segment {
            let offset = self.segment_range(end_segment)?.start();
            let text = self.editor.text();
            let line_start = text[..usize::from(offset)]
                .rfind('\n')
                .map_or(0, |it| it + 1);
            if text[line_start..usize::from(offset)].trim().is_empty() {
                adjust_line_indent(db, self.editor, offset)
                    .map_err(|error| failed(format!("cannot adjust the indent: {error}")))?;
                let text = self.editor.text();
                let indent = text[line_start..].len()
                    - text[line_start..].trim_start_matches([' ', '\t']).len();
                self.set_segment(
                    end_segment,
                    TextRange::empty(TextSize::new((line_start + indent) as u32)),
                );
            }
        }
        Ok(())
    }

    /// `InteractiveTemplateStateProcessor.insertNewLineIndentMarker`: puts a marker on the
    /// blank rest of the line at `offset` so that reformatting indents it.
    fn insert_new_line_indent_marker(
        &mut self,
        offset: TextSize,
    ) -> HookResult<Option<RangeMarkerId>> {
        let is_white_space = |c: u8| matches!(c, b' ' | b'\t' | b'\n');
        let text = self.editor.text().as_bytes();
        let at = usize::from(offset);
        if at == 0 || at >= text.len() || !is_white_space(text[at]) || !is_white_space(text[at - 1])
        {
            return Ok(None);
        }
        let blank_rest = text[at..]
            .iter()
            .take_while(|&&c| c != b'\n')
            .all(|&c| is_white_space(c));
        if !blank_rest {
            return Ok(None);
        }
        self.editor
            .insert_string(offset, NEW_LINE_INDENT_MARKER)
            .map_err(edit_failed)?;
        Ok(Some(self.editor.create_range_marker(TextRange::at(
            offset,
            TextSize::of(NEW_LINE_INDENT_MARKER),
        ))))
    }

    /// `TemplateState.smartIndent`: indents the lines after the first one like the line the
    /// template starts at, or the nearest non-empty line above it.
    fn smart_indent(&mut self, range: TextRange) -> HookResult<()> {
        let text = self.editor.text();
        let line_of = |offset: TextSize| text[..usize::from(offset)].matches('\n').count();
        let line_starts: Vec<usize> = std::iter::once(0)
            .chain(text.match_indices('\n').map(|(i, _)| i + 1))
            .collect();
        let line_text = |line: usize| {
            let start = line_starts[line];
            let end = text[start..].find('\n').map_or(text.len(), |it| start + it);
            &text[start..end]
        };
        let start_line = line_of(range.start());
        let end_line = line_of(range.end());
        if start_line == end_line {
            return Ok(());
        }

        let mut selection = None;
        if let Some(segment) = self.template.segment(SELECTION) {
            let template_text = &self.template.text[..self.template.segments[segment].1];
            let indent = template_text.len() - template_text.trim_end_matches(' ').len();
            let segment_range = self.segment_range(segment)?;
            selection = Some((
                indent,
                line_of(segment_range.start()),
                line_of(segment_range.end()),
            ));
        }

        let Some(indent_line) = (0..=start_line)
            .rev()
            .find(|&line| !line_text(line).is_empty())
        else {
            return Ok(());
        };
        let line = line_text(indent_line);
        let indent = &line[..line.len() - line.trim_start_matches([' ', '\t']).len()];
        if indent.is_empty() && selection.is_none_or(|(indent, _, _)| indent == 0) {
            return Ok(());
        }
        let mut edit = TextEdit::builder();
        for (line, &line_start) in line_starts
            .iter()
            .enumerate()
            .take(end_line + 1)
            .skip(start_line + 1)
        {
            let insert = match selection {
                Some((indent, first, last)) if line > first && line <= last => " ".repeat(indent),
                _ => indent.to_owned(),
            };
            edit.insert(TextSize::new(line_start as u32), insert);
        }
        let edit = edit.finish().map_err(edit_failed)?;
        self.editor.apply_edit(&edit).map_err(edit_failed)
    }

    /// `TemplateState.checkIfTabStop` on start.
    fn is_tab_stop(&self, db: &RoverDb, variable: &Variable) -> HookResult<bool> {
        if variable.always_stop_at {
            return Ok(true);
        }
        let Some(segment) = self.template.segment(&variable.name) else {
            return Ok(false);
        };
        let context = self.context_at(db, self.segment_range(segment)?.start());
        Ok(variable
            .expression
            .calculate(&self.values(), &context)
            .is_none())
    }

    /// Runs the template in the editor: the variables are visited in the order of their
    /// declaration, the caret ends at `$END$`.
    fn run_in_editor(&mut self, db: &RoverDb) -> HookResult<()> {
        commit(db, self.editor)?;
        let template = self.template;
        let mut segments = Vec::new();
        for variable in &template.variables {
            let mirror_of = match &variable.expression {
                Expr::Variable(name, _)
                    if *name != variable.name && template.segment(name).is_some() =>
                {
                    Some(name.clone())
                }
                _ => None,
            };
            let always_stop_at = self.is_tab_stop(db, variable)?;
            let occurrences = template
                .segments
                .iter()
                .enumerate()
                .filter(|(_, (name, _))| *name == variable.name);
            for (occurrence, (index, _)) in occurrences.enumerate() {
                let range = self.segment_range(index)?;
                segments.push(match (occurrence, &mirror_of) {
                    (0, None) => TemplateSegment {
                        range,
                        variable: variable.name.clone(),
                        expression: TemplateExpression::Constant(
                            self.editor.text()[range].to_owned(),
                        ),
                        always_stop_at,
                    },
                    (0, Some(source)) => TemplateSegment {
                        range,
                        variable: variable.name.clone(),
                        expression: TemplateExpression::Variable(source.clone()),
                        always_stop_at: false,
                    },
                    _ => TemplateSegment {
                        range,
                        variable: format_smolstr!("{}_{occurrence}", variable.name),
                        expression: TemplateExpression::Variable(variable.name.clone()),
                        always_stop_at: false,
                    },
                });
            }
        }
        let range = self.template_range()?;
        let end = match template.segment(END) {
            Some(end) => self.segment_range(end)?.start(),
            None => range.end(),
        };
        self.editor
            .run_template(
                InlineTemplate {
                    range: TextRange::new(range.start(), end.max(range.start())),
                    segments,
                },
                Vec::new(),
            )
            .map_err(edit_failed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_default_templates() {
        let iter = TEMPLATES.iter().find(|it| it.key == "iter").unwrap();
        assert_eq!(iter.text, "for  in  {\n    \n}");
        let names: Vec<&str> = iter
            .segments
            .iter()
            .map(|(name, _)| name.as_str())
            .collect();
        assert_eq!(names, ["VAR", "ITERABLE", "END"]);
        assert!(iter.to_reformat);
        assert!(matches!(
            &iter.variables[1].expression,
            Expr::MacroCall(m, params) if m.name() == "rustCollectionElementName"
                && matches!(&params[..], [Expr::Variable(name, None)] if name == "ITERABLE")
        ));

        let field = TEMPLATES.iter().find(|it| it.key == "f").unwrap();
        assert!(matches!(&field.variables[0].default_value, Expr::Constant(it) if it == "foo"));

        let tfn = TEMPLATES.iter().find(|it| it.key == "tfn").unwrap();
        assert!(!tfn.to_reformat);
        assert!(tfn.is_enabled("RUST_MOD"));
        assert!(!tfn.is_enabled("RUST_ITEM"));
        assert!(!tfn.is_enabled("RUST_STRUCT"));
        assert!(!tfn.is_enabled("RUST_STATEMENT"));
    }

    #[test]
    fn matches_the_longest_key() {
        let keys = |text: &str| {
            find_matching_templates(text, text.len())
                .into_iter()
                .map(|it| it.key.as_str())
                .collect::<Vec<_>>()
        };
        assert_eq!(keys("implt"), ["implt"]);
        assert_eq!(keys("x.tfn"), ["tfn"]);
        assert!(keys("xtfn").is_empty());
        assert!(keys("").is_empty());
    }
}
