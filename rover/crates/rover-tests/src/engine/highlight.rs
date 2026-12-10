//! Highlighting with annotators and inspections, and the quick fixes and intentions available at
//! the caret: what `CodeInsightTestFixture.checkHighlighting`, `getAvailableIntentions` and
//! `launchAction` do.

use std::sync::Arc;

use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_core::injected::{
    InjectedLanguage, MultiHostInjector, MultiHostRegistrar, RsDoctestLanguageInjector,
};
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiNode, RsNode};
use rover_core::psi::ext::AnyRsPossibleMacroCall;
use rover_core::psi::rs_code_fragment::RsCodeFragment;
use rover_core::psi::rs_file::RsFileBase;
use rover_db::RoverDb;
use rover_ide::actions::macro_expansion::MacroExpansionViewDetails;
use rover_ide::annotator::annotator_base::EnabledAnnotators;
use rover_ide::annotator::rs_external_linter_pass::RsExternalLinterPass;
use rover_ide::annotator::{ALL_ANNOTATORS, RsMacroExpansionHighlightingPass};
use rover_ide::framework::InvokeInside;
use rover_ide::framework::annotator::{InspectionProfile, remove_warnings_covered_by_errors};
use rover_ide::framework::{
    ActionContext, Annotation, AnnotationHolder, Editor, HighlightSeverity, IntentionAction,
    LocalInspection, LocalQuickFix, ProblemDescriptor, ProblemsHolder, annotate_tree,
    find_applicable_intention, find_element_at, inspect_tree,
};
use rover_ide::inspections::RsUnresolvedReferenceInspection;
use rover_ide::inspections::import::RsReferenceImporter;
use rover_ide::intentions::{RsElementBaseIntentionAction, RsShowMacroExpansionIntentionBase};
use rover_ide::inspections::rs_local_inspection_tool::rs_annotation_session;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::parser::parse_file_with_origin;
use rover_syntax::red::{SyntaxElement, SyntaxNode, SyntaxToken, TreeOrigin};
use rover_test_harness::hooks::{HighlightRequest, HookError, HookResult, InspectionOption};
use smol_str::SmolStr;

use super::ssr::{CriteriaError, SearchConfiguration, SsBasedInspection, transform_criteria};
use super::toml_unresolved_reference::TomlUnresolvedReferenceInspection;

/// The syntax tree of a Rust or TOML file.
fn file_root(db: &RoverDb, file: FileId) -> HookResult<SyntaxNode> {
    let is_toml = db
        .file_path(file)
        .is_some_and(|path| path.extension() == Some("toml"));
    let root = if is_toml {
        db.parse_toml_file(file).map(|it| it.syntax().clone())
    } else {
        db.rust_syntax(file)
    };
    root.ok_or_else(|| HookError::Failed(format!("{file:?} has no syntax tree")))
}

fn is_toml(db: &RoverDb, file: FileId) -> bool {
    db.file_path(file)
        .is_some_and(|path| path.extension() == Some("toml"))
}

/// The short name of the inspection class `name`, e.g. `RsUnusedImport` for
/// `RsUnusedImportInspection`.
pub fn inspection_short_name(name: &str) -> &str {
    match inspection(name) {
        Some(inspection) => inspection.short_name(),
        None => name.strip_suffix("Inspection").unwrap_or(name),
    }
}

/// `myFixture.enableInspections(...)`: the profile of the project enables exactly the
/// inspections of `names`.
pub fn enable_inspections<'a>(db: &RoverDb, names: impl IntoIterator<Item = &'a str>) {
    let profile = InspectionProfile::new(names.into_iter().map(inspection_short_name));
    db.register_service(Arc::new(profile));
}

/// The inspection of the class `name`, e.g. `RsBorrowCheckerInspection`.
fn inspection(name: &str) -> Option<&'static dyn LocalInspection> {
    static TOML_PLUGIN_INSPECTIONS: &[&dyn LocalInspection] = &[&TomlUnresolvedReferenceInspection];
    static PLATFORM_INSPECTIONS: &[&dyn LocalInspection] = &[&SsBasedInspection::new()];
    rover_ide::inspections::ALL_INSPECTIONS
        .iter()
        .chain(rover_toml::inspections::ALL_INSPECTIONS)
        .chain(TOML_PLUGIN_INSPECTIONS)
        .chain(PLATFORM_INSPECTIONS)
        .copied()
        .find(|it| {
            let short = it.short_name();
            short == name || name.strip_suffix("Inspection") == Some(short)
        })
}

/// An inspection taking part in highlighting: the registered instance, or one configured with
/// the options of the request.
enum Inspection {
    Registered(&'static dyn LocalInspection),
    Configured(Box<dyn LocalInspection>),
}

impl Inspection {
    fn get(&self) -> &dyn LocalInspection {
        match self {
            Inspection::Registered(inspection) => *inspection,
            Inspection::Configured(inspection) => inspection.as_ref(),
        }
    }
}

fn bool_option(option: &InspectionOption) -> HookResult<bool> {
    option.value.as_bool().ok_or_else(|| {
        HookError::Failed(format!(
            "option `{}` of `{}` must be a boolean",
            option.name, option.inspection
        ))
    })
}

/// The search templates `StructuralSearchProfileActionProvider.createNewInspection` adds to
/// `SSBasedInspection`: objects with the `searchPattern`, the `fileType` it is for and an
/// optional `name`.
fn search_configurations(option: &InspectionOption) -> HookResult<Vec<SearchConfiguration>> {
    let failed = |message: &str| {
        HookError::Failed(format!(
            "option `{}` of `{}`: {message}",
            option.name, option.inspection
        ))
    };
    let configurations = option
        .value
        .as_array()
        .ok_or_else(|| failed("an array of search configurations expected"))?;
    configurations
        .iter()
        .map(|configuration| {
            let field = |name: &str| configuration.get(name).and_then(|it| it.as_str());
            let pattern = field("searchPattern").ok_or_else(|| failed("no `searchPattern`"))?;
            if let Some(file_type) = field("fileType")
                && file_type != rover_base::constants::RsFileType::NAME
            {
                return Err(HookError::Unsupported(format!(
                    "structural search in `{file_type}` files is not supported"
                )));
            }
            let criteria = transform_criteria(pattern).map_err(|error| match error {
                CriteriaError::Malformed(message) => {
                    failed(&format!("malformed pattern `{pattern}`: {message}"))
                }
                CriteriaError::Unsupported(message) => HookError::Unsupported(message),
            })?;
            Ok(SearchConfiguration {
                name: field("name").unwrap_or(pattern).to_owned(),
                criteria,
            })
        })
        .collect()
}

/// `inspection` with `options` applied, the way tests set the properties of the inspection
/// instance of their profile.
fn configure(
    inspection: &'static dyn LocalInspection,
    options: &[&InspectionOption],
) -> HookResult<Inspection> {
    if options.is_empty() {
        return Ok(Inspection::Registered(inspection));
    }
    let unsupported = |option: &InspectionOption| {
        HookError::Unsupported(format!(
            "option `{}` of `{}` is not supported",
            option.name, option.inspection
        ))
    };
    match inspection.short_name() {
        "RsUnresolvedReference" => {
            let mut configured = RsUnresolvedReferenceInspection::default();
            for option in options {
                match option.name.as_str() {
                    "ignoreWithoutQuickFix" => {
                        configured.ignore_without_quick_fix = bool_option(option)?
                    }
                    _ => return Err(unsupported(option)),
                }
            }
            Ok(Inspection::Configured(Box::new(configured)))
        }
        SsBasedInspection::SHORT_NAME => {
            let mut configured = SsBasedInspection::new();
            for option in options {
                match option.name.as_str() {
                    "configurations" => configured
                        .configurations
                        .extend(search_configurations(option)?),
                    _ => return Err(unsupported(option)),
                }
            }
            Ok(Inspection::Configured(Box::new(configured)))
        }
        _ => Err(unsupported(options[0])),
    }
}

/// The annotators and inspections taking part in highlighting.
struct Passes {
    annotators: Vec<&'static str>,
    inspections: Vec<Inspection>,
    external_linter: bool,
}

/// The highlighting pass running the external linter (`cargo check` or `clippy`), which takes
/// part in highlighting like an annotator.
pub const EXTERNAL_LINTER_PASS: &str = "RsExternalLinterPass";

fn passes(request: &HighlightRequest) -> HookResult<Passes> {
    let mut passes = Passes {
        annotators: Vec::new(),
        inspections: Vec::new(),
        external_linter: false,
    };
    for name in request.annotators.iter().chain(&request.inspections) {
        if name == EXTERNAL_LINTER_PASS {
            passes.external_linter = true;
        } else if let Some((annotator, _)) =
            ALL_ANNOTATORS.iter().find(|(it, _)| *it == name.as_str())
        {
            passes.annotators.push(annotator);
        } else if let Some(inspection) = inspection(name) {
            if !passes
                .inspections
                .iter()
                .any(|it| it.get().short_name() == inspection.short_name())
            {
                let options: Vec<&InspectionOption> = request
                    .inspection_options
                    .iter()
                    .filter(|option| {
                        self::inspection(&option.inspection)
                            .is_some_and(|it| it.short_name() == inspection.short_name())
                    })
                    .collect();
                passes.inspections.push(configure(inspection, &options)?);
            }
        } else if name.is_empty() {
            return Err(HookError::Unsupported(
                "the test class does not name its inspection".to_owned(),
            ));
        } else {
            return Err(HookError::Unsupported(format!(
                "`{name}` is neither a ported annotator nor a ported inspection"
            )));
        }
    }
    Ok(passes)
}

/// The highlighting of a parse error, `DefaultHighlightVisitor.createErrorElementInfo`: empty
/// error elements highlight the next character, or the end of the line.
fn parse_error_annotations(root: &SyntaxNode, text: &str) -> Vec<Annotation> {
    let len = TextSize::of(text);
    root.descendants()
        .filter_map(|node| {
            let message = node.error_message()?.to_owned();
            let range = node.text_range();
            if !range.is_empty() {
                return Some(Annotation::new(
                    range,
                    HighlightSeverity::Error,
                    Some(message),
                ));
            }
            let offset = range.start();
            let next = text[usize::from(offset)..].chars().next();
            let mut annotation = match next {
                Some(c) if c != '\n' && c != '\r' => Annotation::new(
                    TextRange::at(offset, TextSize::new(c.len_utf8() as u32)),
                    HighlightSeverity::Error,
                    Some(message),
                ),
                _ => {
                    let range = if offset > TextSize::new(0) || offset == len {
                        TextRange::empty(offset)
                    } else {
                        TextRange::at(offset, TextSize::new(1))
                    };
                    let mut annotation =
                        Annotation::new(range, HighlightSeverity::Error, Some(message));
                    annotation.after_end_of_line = true;
                    annotation
                }
            };
            annotation.needs_update_on_typing = false;
            Some(annotation)
        })
        .collect()
}

/// A Rust file injected into a code fence of a doc comment: its text and the ranges of the text
/// that come from the host, each with the corresponding range of the host file, IntelliJ's
/// editable fragments of an injected document.
struct Doctest {
    text: String,
    fragments: Vec<(TextRange, TextRange)>,
}

/// The Rust files `RsDoctestLanguageInjector` injects into the code fences of `root`.
fn doctests(db: &RoverDb, root: &SyntaxNode) -> Vec<Doctest> {
    let injector = RsDoctestLanguageInjector;
    let hosts = root
        .descendants_with_tokens()
        .filter_map(SyntaxElement::into_node)
        .filter(|node| {
            injector
                .elements_to_inject_in()
                .iter()
                .any(|kind| kind.raw() == node.kind())
        });
    let mut registrar = MultiHostRegistrar::new();
    for host in hosts {
        injector.get_languages_to_inject(db, &mut registrar, &PsiNode::new(RsNode::from(host)));
    }
    let root_text = root.text();
    registrar
        .into_injections()
        .into_iter()
        .filter(|injection| injection.language == InjectedLanguage::Rust)
        .map(|injection| {
            let mut text = String::new();
            let mut fragments = Vec::new();
            for place in &injection.places {
                text.push_str(place.prefix.as_deref().unwrap_or_default());
                let host = place.range_in_host + place.host.ptr.text_range().start();
                fragments.push((TextRange::at(TextSize::of(&text), host.len()), host));
                text.push_str(&root_text[host]);
                text.push_str(place.suffix.as_deref().unwrap_or_default());
            }
            Doctest { text, fragments }
        })
        .collect()
}

/// The host ranges of the injected fragments of `file`, the `INJECTED_LANGUAGE_FRAGMENT`
/// highlights of `InjectedGeneralHighlightingPass`.
pub fn injected_fragments(db: &RoverDb, file: FileId) -> HookResult<Vec<TextRange>> {
    if is_toml(db, file) {
        return Ok(Vec::new());
    }
    let root = file_root(db, file)?;
    Ok(doctests(db, &root)
        .iter()
        .flat_map(|doctest| &doctest.fragments)
        .map(|&(_, host)| host)
        .filter(|range| !range.is_empty())
        .collect())
}

/// The syntax errors of the files injected into `root`, mapped to the editable fragments of
/// the host they intersect, like `InjectedGeneralHighlightingPass.addPatchedInfos`.
fn injected_syntax_errors(db: &RoverDb, root: &SyntaxNode) -> Vec<Annotation> {
    let mut annotations = Vec::new();
    for Doctest { text, fragments } in doctests(db, root) {
        let injected = parse_file_with_origin(&text, TreeOrigin::synthetic()).syntax_node();
        for error in parse_error_annotations(&injected, &text) {
            let to_host = |range: TextRange, (injected, host): (TextRange, TextRange)| {
                range - injected.start() + host.start()
            };
            let ranges: Vec<TextRange> = if error.range.is_empty() {
                fragments
                    .iter()
                    .find(|(injected, _)| injected.contains_inclusive(error.range.start()))
                    .map(|&fragment| to_host(error.range, fragment))
                    .into_iter()
                    .collect()
            } else {
                fragments
                    .iter()
                    .filter_map(|&fragment| {
                        let range = error.range.intersect(fragment.0)?;
                        (!range.is_empty()).then(|| to_host(range, fragment))
                    })
                    .collect()
            };
            for range in ranges {
                let mut annotation = Annotation::new(range, error.severity, error.message.clone());
                annotation.after_end_of_line = error.after_end_of_line;
                annotation.needs_update_on_typing = error.needs_update_on_typing;
                annotations.push(annotation);
            }
        }
    }
    annotations
}

/// The description of a highlighted problem, `LocalInspectionsPass.createHighlightInfo`:
/// `#ref` stands for the text of the problem range, and HTML is reduced to plain text.
fn plain_message(description: &str, problem_text: &str) -> String {
    let message = description
        .replace("#ref", problem_text)
        .replace("#loc", "");
    if !message.starts_with("<html>") {
        return message;
    }
    let mut stripped = message.as_str();
    stripped = stripped.strip_prefix("<html>").unwrap_or(stripped);
    stripped = stripped.strip_prefix("<body>").unwrap_or(stripped);
    stripped = stripped.strip_suffix("</html>").unwrap_or(stripped);
    stripped = stripped.strip_suffix("</body>").unwrap_or(stripped);
    let mut without_tags = String::with_capacity(stripped.len());
    let mut rest = stripped;
    while let Some(start) = rest.find('<') {
        match rest[start..].find('>') {
            Some(end) => {
                without_tags.push_str(&rest[..start]);
                rest = &rest[start + end + 1..];
            }
            None => break,
        }
    }
    without_tags.push_str(rest);
    unescape_xml_entities(&without_tags)
        .replace("&nbsp;", " ")
        .replace("&#32;", " ")
}

/// `StringUtil.unescapeXmlEntities`.
fn unescape_xml_entities(text: &str) -> String {
    const ENTITIES: [(&str, &str); 5] = [
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&amp;", "&"),
        ("&#39;", "'"),
        ("&quot;", "\""),
    ];
    let mut result = String::with_capacity(text.len());
    let mut rest = text;
    'outer: while !rest.is_empty() {
        for (entity, replacement) in ENTITIES {
            if let Some(after) = rest.strip_prefix(entity) {
                result.push_str(replacement);
                rest = after;
                continue 'outer;
            }
        }
        let c = rest.chars().next().expect("invariant: rest is not empty");
        result.push(c);
        rest = &rest[c.len_utf8()..];
    }
    result
}

fn problem_to_annotation(
    problem: ProblemDescriptor,
    inspection: &dyn LocalInspection,
    text: &str,
) -> Annotation {
    let severity = problem
        .highlight_type
        .severity(inspection.default_severity());
    let problem_text = text
        .get(usize::from(problem.range.start())..usize::from(problem.range.end()))
        .unwrap_or_default();
    let message = plain_message(&problem.description, problem_text);
    let mut annotation = Annotation::new(problem.range, severity, Some(message));
    annotation.tooltip = Some(problem.description);
    annotation.highlight_kind = Some(problem.highlight_type);
    annotation.after_end_of_line = problem.after_end_of_line;
    annotation.fixes = problem.fixes;
    annotation
}

/// A highlight with the inspection reporting it, `HighlightInfo.inspectionToolId`.
pub struct HighlightInfo {
    pub annotation: Annotation,
    /// The short name of the inspection, `None` for parse errors, annotators and the external
    /// linter.
    pub inspection_tool_id: Option<&'static str>,
}

/// All highlighting of a file: parse errors, the enabled annotators and inspections.
pub fn highlight(
    db: &RoverDb,
    file: FileId,
    request: &HighlightRequest,
) -> HookResult<Vec<Annotation>> {
    Ok(highlight_infos(db, file, request)?
        .into_iter()
        .map(|it| it.annotation)
        .collect())
}

/// Like [`highlight`], with the inspection of every highlight.
pub fn highlight_infos(
    db: &RoverDb,
    file: FileId,
    request: &HighlightRequest,
) -> HookResult<Vec<HighlightInfo>> {
    let without_tool = |annotation| HighlightInfo {
        annotation,
        inspection_tool_id: None,
    };
    let passes = passes(request)?;
    enable_inspections(db, request.inspections.iter().map(SmolStr::as_str));
    let root = file_root(db, file)?;
    let text = db.file_text(file).unwrap_or_default();
    let mut general = parse_error_annotations(&root, &text);
    if !is_toml(db, file) {
        general.extend(injected_syntax_errors(db, &root));
    }
    let mut expansions = Vec::new();
    if !passes.annotators.is_empty() && !is_toml(db, file) {
        let enabled = EnabledAnnotators::get(db);
        for annotator in &passes.annotators {
            enabled.enable(annotator);
        }
        let mut session = rs_annotation_session(file);
        if request.batch_mode {
            session = session.batch_mode();
        }
        let mut holder = AnnotationHolder::new(session);
        let annotators: Vec<_> = ALL_ANNOTATORS.iter().map(|(_, it)| *it).collect();
        annotate_tree(db, &root, &annotators, &mut holder);
        general.extend(holder.into_annotations());
        let mut pass = RsMacroExpansionHighlightingPass::new(file, root.text_range());
        pass.do_collect_information(db);
        expansions = pass.into_results();
    }
    if !request.batch_mode && !is_toml(db, file) {
        general.extend(super::web_references::hyperlink_annotations(db, &root));
    }
    let mut infos: Vec<HighlightInfo> = remove_warnings_covered_by_errors(general)
        .into_iter()
        .chain(expansions)
        .map(without_tool)
        .collect();

    for inspection in &passes.inspections {
        let inspection = inspection.get();
        let tool_id = inspection.short_name();
        let mut session = rs_annotation_session(file);
        if request.batch_mode {
            session = session.batch_mode();
        }
        let mut holder = ProblemsHolder::new(session);
        inspect_tree(db, &root, inspection, &mut holder);
        infos.extend(
            holder
                .into_problems()
                .into_iter()
                .map(|problem| HighlightInfo {
                    annotation: problem_to_annotation(problem, inspection, &text),
                    inspection_tool_id: Some(tool_id),
                }),
        );
    }

    if passes.external_linter && !is_toml(db, file) {
        let mut pass = RsExternalLinterPass::new(file);
        pass.do_collect_information(db);
        let highlights = pass.do_apply_information_to_editor(db).ok_or_else(|| {
            HookError::Failed("the external linter result is outdated".to_owned())
        })?;
        infos.extend(highlights.into_iter().map(without_tool));
    }
    Ok(infos)
}

/// The code fragment with the text `text` made by the Kotlin constructor `constructor` in the
/// context of the innermost Rust element at `offset` of `file`.
pub(super) fn code_fragment(
    db: &RoverDb,
    file: FileId,
    offset: TextSize,
    constructor: &str,
    text: &str,
) -> HookResult<RsCodeFragment> {
    let root = file_root(db, file)?;
    let context = find_element_at(&root, offset)
        .and_then(|token| {
            token
                .parent_ancestors()
                .find_map(|node| AnyRsElement::from_psi_node(PsiNode::new(RsNode::from(node))))
        })
        .ok_or_else(|| HookError::Failed("no Rust element at the caret".to_owned()))?;
    match constructor {
        "RsExpressionCodeFragment" => Ok(RsCodeFragment::new_expression(text, context, None)),
        "RsDebuggerExpressionCodeFragment" => {
            Ok(RsCodeFragment::new_debugger_expression(text, context))
        }
        "RsStatementCodeFragment" => Ok(RsCodeFragment::new_statement(text, context)),
        other => Err(HookError::Unsupported(format!(
            "code fragments made by `{other}` are not supported"
        ))),
    }
}

/// `RsAnnotationTestBase.checkByCodeFragment`: annotators and inspections on a code fragment in
/// the context of the innermost Rust element at `offset`.
pub fn highlight_code_fragment(
    db: &RoverDb,
    file: FileId,
    offset: TextSize,
    constructor: &str,
    text: &str,
    request: &HighlightRequest,
) -> HookResult<Vec<Annotation>> {
    let passes = passes(request)?;
    let fragment = code_fragment(db, file, offset, constructor, text)?;
    let root = fragment.root().clone();
    let mut annotations = parse_error_annotations(&root, text);
    if !passes.annotators.is_empty() {
        let enabled = EnabledAnnotators::get(db);
        for annotator in &passes.annotators {
            enabled.enable(annotator);
        }
        let mut holder = AnnotationHolder::new(rs_annotation_session(file));
        let annotators: Vec<_> = ALL_ANNOTATORS.iter().map(|(_, it)| *it).collect();
        annotate_tree(db, &root, &annotators, &mut holder);
        annotations.extend(holder.into_annotations());
    }
    for inspection in &passes.inspections {
        let inspection = inspection.get();
        let mut holder = ProblemsHolder::new(rs_annotation_session(file));
        inspect_tree(db, &root, inspection, &mut holder);
        annotations.extend(
            holder
                .into_problems()
                .into_iter()
                .map(|problem| problem_to_annotation(problem, inspection, text)),
        );
    }
    Ok(annotations)
}

/// All intentions, of Rust and of `Cargo.toml` files.
pub(crate) fn all_intentions() -> impl Iterator<Item = &'static dyn IntentionAction> {
    static TOML_INTENTIONS: &[&dyn IntentionAction] = &[
        &rover_toml::intentions::ExpandDependencySpecificationIntention,
        &rover_toml::intentions::SimplifyDependencySpecificationIntention,
    ];
    rover_ide::intentions::ALL_INTENTIONS
        .iter()
        .chain(TOML_INTENTIONS)
        .copied()
}

/// The macro expansion intention of `RsShowMacroExpansionIntentionBaseTest`, which expands
/// recursively and shows nothing.
struct RsShowMacroExpansionIntention;

impl RsShowMacroExpansionIntentionBase for RsShowMacroExpansionIntention {
    fn expand_recursively(&self) -> bool {
        true
    }

    fn show_expansion(&self, _ctx: &mut ActionContext<'_>, _details: MacroExpansionViewDetails) {}
}

impl RsElementBaseIntentionAction for RsShowMacroExpansionIntention {
    type Ctx = AnyRsPossibleMacroCall;

    fn text(&self) -> String {
        String::new()
    }

    fn family_name(&self) -> String {
        RsElementBaseIntentionAction::text(self)
    }

    fn attribute_macro_handling_strategy(&self) -> InvokeInside {
        InvokeInside::MacroCall
    }

    fn function_like_macro_handling_strategy(&self) -> InvokeInside {
        InvokeInside::MacroCall
    }

    fn starts_in_write_action(&self) -> bool {
        false
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<AnyRsPossibleMacroCall> {
        RsShowMacroExpansionIntentionBase::find_applicable_context(self, db, editor, element)
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: AnyRsPossibleMacroCall) {
        RsShowMacroExpansionIntentionBase::invoke(self, ctx, applicable)
    }
}

/// Intentions that tests define and register themselves, found by class name only.
static TEST_INTENTIONS: &[&dyn IntentionAction] = &[&RsShowMacroExpansionIntention];

pub(crate) fn intention_by_class(name: &str) -> HookResult<&'static dyn IntentionAction> {
    all_intentions()
        .chain(TEST_INTENTIONS.iter().copied())
        .find(|it| it.class_name() == name)
        .ok_or_else(|| HookError::Unsupported(format!("intention `{name}` is not ported")))
}

/// What can be invoked at the caret.
enum Available {
    Fix(Box<dyn LocalQuickFix>),
    Intention(
        &'static dyn IntentionAction,
        rover_ide::framework::IntentionContext,
    ),
}

impl Available {
    fn name(&self) -> String {
        match self {
            Available::Fix(fix) => fix.name(),
            Available::Intention(_, ctx) => ctx.text().to_owned(),
        }
    }

    /// What makes two actions the same in the list of available actions,
    /// `IntentionActionWithTextCaching.equals`: the action class (the family of a fix) and the
    /// text.
    fn identity(&self) -> (String, String) {
        let class = match self {
            Available::Fix(fix) => fix.family_name(),
            Available::Intention(intention, _) => intention.class_name().to_owned(),
        };
        (class, self.name())
    }
}

/// The quick fixes of the highlighting at the caret and the intentions applicable there, like
/// `ShowIntentionsPass.getActionsToShow`.
fn available(
    db: &RoverDb,
    editor: &Editor,
    request: &HighlightRequest,
) -> HookResult<Vec<Available>> {
    let file = editor.file_id();
    let caret = editor.caret_offset();
    let mut result = Vec::new();
    for annotation in highlight(db, file, request)? {
        if annotation.range.start() <= caret && caret <= annotation.range.end() {
            result.extend(annotation.fixes.into_iter().map(Available::Fix));
        }
    }
    let root = file_root(db, file)?;
    for intention in all_intentions() {
        if let Some(ctx) = find_applicable_intention(db, editor, &root, intention) {
            result.push(Available::Intention(intention, ctx));
        }
    }
    let mut seen = std::collections::HashSet::new();
    result.retain(|it| seen.insert(it.identity()));
    Ok(result)
}

pub fn available_intentions(
    db: &RoverDb,
    editor: &Editor,
    request: &HighlightRequest,
) -> HookResult<Vec<String>> {
    Ok(available(db, editor, request)?
        .iter()
        .map(Available::name)
        .collect())
}

fn commit(ctx: &mut ActionContext<'_>) -> HookResult<()> {
    ctx.commit()
        .map_err(|error| HookError::Failed(format!("cannot apply the action: {error}")))
}

pub fn apply_intention(
    db: &RoverDb,
    editor: &mut Editor,
    request: &HighlightRequest,
    name: &str,
) -> HookResult<Option<String>> {
    let action = available(db, editor, request)?
        .into_iter()
        .find(|it| it.name() == name)
        .ok_or_else(|| HookError::Failed(format!("`{name}` is not available at the caret")))?;
    let mut ui = super::editing::mock_trait_member_chooser_ui();
    let mut ctx = ActionContext::new(db).with_editor(editor);
    if let Some(ui) = ui.as_mut() {
        ctx = ctx.with_ui(ui);
    }
    match action {
        Available::Fix(fix) => fix.apply(&mut ctx),
        Available::Intention(intention, applicable) => intention.invoke(&mut ctx, applicable),
    }
    commit(&mut ctx)?;
    Ok(None)
}

/// Highlighting followed by `ShowAutoImportPass` with `canChangeFileSilently`: the importer
/// computes the imports at the start of every highlight with quick fixes that doesn't contain
/// the caret, then all of them are applied.
pub fn highlight_allowing_modifications(
    db: &RoverDb,
    editor: &mut Editor,
    request: &HighlightRequest,
) -> HookResult<()> {
    let file_id = editor.file_id();
    let caret = editor.caret_offset();
    let annotations = highlight(db, file_id, request)?;
    let Some(file) = RsFileBase::from_file_id(db, file_id) else {
        return Ok(());
    };
    let importer = RsReferenceImporter;
    if !importer.is_add_unambiguous_imports_on_the_fly_enabled(db, &file) {
        return Ok(());
    }
    let actions: Vec<_> = annotations
        .iter()
        .filter(|it| !it.fixes.is_empty() && !it.range.contains_inclusive(caret))
        .filter_map(|it| {
            importer.compute_auto_import_at_offset(db, &file, it.range.start(), false)
        })
        .collect();
    for action in actions {
        action(&mut ActionContext::new(db).with_editor(editor));
    }
    Ok(())
}

pub fn is_intention_available(db: &RoverDb, editor: &Editor, intention: &str) -> HookResult<bool> {
    let intention = intention_by_class(intention)?;
    let root = file_root(db, editor.file_id())?;
    Ok(find_applicable_intention(db, editor, &root, intention).is_some())
}

pub fn invoke_intention(
    db: &RoverDb,
    editor: &mut Editor,
    intention: &str,
) -> HookResult<Option<String>> {
    let intention = intention_by_class(intention)?;
    let root = file_root(db, editor.file_id())?;
    let applicable = find_applicable_intention(db, editor, &root, intention)
        .ok_or_else(|| HookError::Failed("the intention is not available".to_owned()))?;
    let mut ctx = ActionContext::new(db).with_editor(editor);
    intention.invoke(&mut ctx, applicable);
    commit(&mut ctx)?;
    Ok(None)
}
