use std::sync::{Arc, Mutex};

use rover_base::colors::RsColor;
use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_base::vfs::VfsPath;
use rover_core::psi::element::{PsiElement, PsiNode, RsNode};
use rover_core::psi::rs_code_fragment::RsCodeFragment;
use rover_core::psi::rs_file::RsFileBase;
use rover_db::{Change, RoverDb};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsFunction;
use rover_syntax::red::SyntaxToken;
use rover_syntax::text_edit::TextEdit;
use serde_json::json;
use smol_str::SmolStr;

use super::*;

fn offset(n: u32) -> TextSize {
    TextSize::new(n)
}

fn range(start: u32, end: u32) -> TextRange {
    TextRange::new(offset(start), offset(end))
}

fn add_file(db: &RoverDb, path: &str, text: &str) -> FileId {
    let path = VfsPath::new_memory(path);
    db.apply_change(Change::new().set_file_text(path.clone(), text).clone())
        .unwrap();
    db.vfs().file_id(&path).unwrap()
}

fn functions(db: &RoverDb, file_id: FileId) -> Vec<PsiNode<RsFunction>> {
    db.rust_syntax(file_id)
        .unwrap()
        .descendants()
        .filter_map(RsFunction::cast)
        .map(PsiNode::new)
        .collect()
}

struct NamedFix(&'static str, bool);

impl LocalQuickFix for NamedFix {
    fn family_name(&self) -> String {
        self.0.to_owned()
    }

    fn apply(&self, _ctx: &mut ActionContext<'_>) {}

    fn supports_macros(&self) -> bool {
        self.1
    }
}

struct HiddenElements;

impl MacroExpansionMapper for HiddenElements {
    fn exists_after_expansion(&self, _db: &RoverDb, _element: &PsiNode<RsNode>) -> bool {
        false
    }

    fn map_to_macro_call(
        &self,
        _db: &RoverDb,
        _element: &PsiNode<RsNode>,
        _range_in_element: TextRange,
    ) -> Option<(PsiNode<RsNode>, TextRange)> {
        None
    }

    fn macro_call_path(
        &self,
        _db: &RoverDb,
        _element: &PsiNode<RsNode>,
    ) -> Option<PsiNode<RsNode>> {
        None
    }
}

/// Maps every element of another file to the first function of `target` at the same relative
/// range, standing in for a macro call the element is expanded from.
struct MapToFunction(FileId);

impl MacroExpansionMapper for MapToFunction {
    fn exists_after_expansion(&self, _db: &RoverDb, _element: &PsiNode<RsNode>) -> bool {
        true
    }

    fn map_to_macro_call(
        &self,
        db: &RoverDb,
        _element: &PsiNode<RsNode>,
        range_in_element: TextRange,
    ) -> Option<(PsiNode<RsNode>, TextRange)> {
        let function = functions(db, self.0).into_iter().next()?;
        Some((function.psi(), range_in_element))
    }

    fn macro_call_path(
        &self,
        _db: &RoverDb,
        _element: &PsiNode<RsNode>,
    ) -> Option<PsiNode<RsNode>> {
        None
    }
}

#[test]
fn annotation_holder_annotates_elements_of_the_file() {
    let db = RoverDb::new();
    let file_id = add_file(&db, "/main.rs", "fn foo() {}\nfn bar() {}\n");
    let other_id = add_file(&db, "/other.rs", "fn baz() {}\n");
    let fns = functions(&db, file_id);
    let mut holder = AnnotationHolder::new(AnnotationSession::new(file_id));
    {
        let mut rs_holder = RsAnnotationHolder::new(&mut holder);
        rs_holder.create_error_annotation(
            &db,
            &fns[0],
            Some("bad foo".to_owned()),
            vec![Box::new(NamedFix("Remove foo", false))],
        );
        rs_holder.create_weak_warning_annotation(&db, &fns[1], None, Vec::new());
        let other = functions(&db, other_id);
        rs_holder.create_error_annotation(&db, &other[0], Some("elsewhere".to_owned()), Vec::new());
    }
    holder.set_current_element(range(15, 18));
    holder
        .new_annotation(HighlightSeverity::Warning, "named bar")
        .text_attributes(RsColor::Function)
        .error_code("E0001")
        .create();
    holder.set_current_element(range(3, 6));
    holder
        .new_silent_annotation(HighlightSeverity::TextAttributes)
        .create();

    let annotations = holder.into_annotations();
    assert_eq!(annotations.len(), 4);
    assert_eq!(annotations[0].range, range(0, 11));
    assert_eq!(annotations[0].severity, HighlightSeverity::Error);
    assert_eq!(annotations[0].tooltip(), Some("bad foo"));
    assert_eq!(annotations[0].fixes.len(), 1);
    assert_eq!(annotations[0].fixes[0].name(), "Remove foo");
    assert_eq!(annotations[1].range, range(12, 23));
    assert_eq!(annotations[1].severity, HighlightSeverity::WeakWarning);
    assert_eq!(annotations[1].message, None);
    assert_eq!(annotations[2].range, range(15, 18));
    assert_eq!(annotations[2].text_attributes, Some(RsColor::Function));
    assert_eq!(annotations[2].error_code.as_deref(), Some("E0001"));
    assert_eq!(annotations[3].range, range(3, 6));
    assert_eq!(annotations[3].tooltip(), None);
}

#[test]
fn annotation_holder_drops_warnings_covered_by_errors() {
    let mut holder = AnnotationHolder::new(AnnotationSession::new(FileId(0)));
    holder.set_current_element(range(0, 11));
    holder
        .new_annotation(HighlightSeverity::Error, "error")
        .create();
    holder.set_current_element(range(3, 6));
    holder
        .new_annotation(HighlightSeverity::Warning, "covered")
        .create();
    holder
        .new_silent_annotation(HighlightSeverity::TextAttributes)
        .create();
    holder.set_current_element(range(8, 14));
    holder
        .new_annotation(HighlightSeverity::Warning, "overlapping")
        .create();

    let annotations = holder.into_annotations();
    let ranges: Vec<_> = annotations
        .iter()
        .map(|it| (it.range, it.severity))
        .collect();
    assert_eq!(
        ranges,
        vec![
            (range(0, 11), HighlightSeverity::Error),
            (range(3, 6), HighlightSeverity::TextAttributes),
            (range(8, 14), HighlightSeverity::Warning),
        ]
    );
}

#[test]
fn annotation_holder_skips_elements_absent_after_expansion() {
    let db = RoverDb::new();
    let file_id = add_file(&db, "/main.rs", "fn foo() {}\n");
    let session = AnnotationSession::new(file_id).with_expansion_mapper(Arc::new(HiddenElements));
    let mut holder = AnnotationHolder::new(session);
    let function = functions(&db, file_id).remove(0);
    let created = RsAnnotationHolder::new(&mut holder)
        .new_error_annotation(&db, &function, Some("hidden".to_owned()), Vec::new())
        .is_some();
    assert!(!created);
    assert!(holder.annotations().is_empty());
}

#[test]
fn problems_holder_maps_and_filters_problems() {
    let db = RoverDb::new();
    let file_id = add_file(&db, "/main.rs", "fn foo() {}\nfn bar() {}\n");
    let expansion_id = add_file(&db, "/expansion.rs", "fn expanded() {}\n");
    let fns = functions(&db, file_id);
    let expanded = functions(&db, expansion_id).remove(0);

    let mut holder = ProblemsHolder::new(AnnotationSession::new(file_id).batch_mode());
    let mut rs_holder = RsProblemsHolder::new(&mut holder);
    rs_holder.register_problem_with_highlight_type(
        &db,
        &fns[0],
        "info",
        ProblemHighlightType::Information,
        Vec::new(),
    );
    rs_holder.register_problem_with_range_in_element(
        &db,
        &fns[1],
        range(3, 6),
        "bar name",
        Vec::new(),
        false,
    );
    rs_holder.register_problem_with_end_element(
        &db,
        &fns[0],
        &fns[1],
        "both",
        ProblemHighlightType::GenericErrorOrWarning,
        vec![Box::new(NamedFix("Fix both", false))],
    );
    rs_holder.register_problem(&db, &expanded, "unmapped", Vec::new());
    let problems = holder.into_problems();
    assert_eq!(problems.len(), 2);
    assert_eq!(problems[0].range, range(15, 18));
    assert_eq!(problems[0].description, "bar name");
    assert!(!problems[0].is_on_the_fly);
    assert_eq!(problems[1].range, range(0, 23));
    assert_eq!(problems[1].fixes.len(), 1);

    let session =
        AnnotationSession::new(file_id).with_expansion_mapper(Arc::new(MapToFunction(file_id)));
    let mut holder = ProblemsHolder::new(session);
    let mut rs_holder = RsProblemsHolder::new(&mut holder);
    rs_holder.register_problem_with_highlight_type(
        &db,
        &fns[0],
        "info",
        ProblemHighlightType::Information,
        Vec::new(),
    );
    rs_holder.register_problem(
        &db,
        &expanded,
        "in macro",
        vec![
            Box::new(NamedFix("plain", false)),
            Box::new(NamedFix("macro aware", true)),
        ],
    );
    let problems = holder.into_problems();
    assert_eq!(problems.len(), 2);
    assert_eq!(
        problems[0].highlight_type,
        ProblemHighlightType::Information
    );
    assert_eq!(problems[1].range, range(0, 16));
    let fixes: Vec<String> = problems[1].fixes.iter().map(|fix| fix.name()).collect();
    assert_eq!(fixes, ["macro aware"]);
}

struct FunctionNameAnnotator;

impl Annotator for FunctionNameAnnotator {
    fn annotate(
        &self,
        _db: &RoverDb,
        element: &rover_syntax::red::SyntaxElement,
        holder: &mut AnnotationHolder,
    ) {
        if let Some(token) = element.as_token()
            && token.text() == "foo"
        {
            holder
                .new_silent_annotation(HighlightSeverity::TextAttributes)
                .text_attributes(RsColor::Function)
                .create();
        }
    }
}

#[test]
fn annotators_visit_every_token() {
    let db = RoverDb::new();
    let file_id = add_file(&db, "/main.rs", "fn foo() { foo(); }\n");
    let mut holder = AnnotationHolder::new(AnnotationSession::new(file_id));
    annotate_tree(
        &db,
        &db.rust_syntax(file_id).unwrap(),
        &[&FunctionNameAnnotator],
        &mut holder,
    );
    let ranges: Vec<TextRange> = holder.annotations().iter().map(|it| it.range).collect();
    assert_eq!(ranges, [range(3, 6), range(11, 14)]);
}

struct FunctionNameErrorAnnotator;

impl Annotator for FunctionNameErrorAnnotator {
    fn annotate(
        &self,
        db: &RoverDb,
        element: &rover_syntax::red::SyntaxElement,
        holder: &mut AnnotationHolder,
    ) {
        if let Some(node) = element.as_node()
            && node.text() == "foo"
        {
            let element = PsiNode::new(RsNode::from(node.clone()));
            RsAnnotationHolder::new(holder).create_error_annotation(db, &element, None, Vec::new());
        }
    }
}

#[test]
fn annotations_of_code_fragment_are_in_fragment() {
    let db = RoverDb::new();
    let file_id = add_file(&db, "/main.rs", "fn foo() { foo(); }\n");
    let context = functions(&db, file_id).remove(0);
    let fragment = RsCodeFragment::new_expression("1 + foo()", context.into(), None);
    let mut holder = AnnotationHolder::new(AnnotationSession::new(file_id));
    annotate_tree(
        &db,
        fragment.root(),
        &[&FunctionNameErrorAnnotator],
        &mut holder,
    );
    let ranges: Vec<TextRange> = holder.annotations().iter().map(|it| it.range).collect();
    assert!(!ranges.is_empty());
    assert!(ranges.iter().all(|it| *it == range(4, 7)));
}

fn lookup_strings(results: &[CompletionResult]) -> Vec<&str> {
    results
        .iter()
        .map(|it| it.element.lookup_string())
        .collect()
}

#[test]
fn completion_result_set_matches_prefix() {
    let mut result = CompletionResultSet::new("fb");
    result.add_all_elements(
        ["foo_bar", "FooBar", "fabric", "bar", "foo_baz_bar"].map(LookupElement::create),
    );
    let mut insensitive = result.case_insensitive();
    insensitive.add_element(LookupElement::create("FooBuz"));
    let results = result.finish();
    assert_eq!(
        lookup_strings(&results),
        ["foo_bar", "foo_baz_bar", "FooBuz"]
    );

    let mut result = CompletionResultSet::new("fo");
    result.add_all_elements(["xfoo", "foo", "Foo", "bar"].map(LookupElement::create));
    let mut result_with_other_prefix = result.with_prefix_matcher("ba");
    result_with_other_prefix.add_element(LookupElement::create("bar"));
    result.add_element(LookupElement::create("baz").with_lookup_string("fob"));
    assert_eq!(result.len(), 4);
    assert_eq!(
        lookup_strings(&result.finish()),
        ["bar", "baz", "foo", "xfoo"]
    );
}

#[test]
fn completion_result_set_sorts_by_priority_and_stops() {
    let mut result = CompletionResultSet::new("");
    result.add_element(LookupElement::create("alpha"));
    result.add_element(LookupElement::create("omega").with_priority(10.0));
    result.add_element(LookupElement::create("beta"));
    result.stop_here();
    assert!(result.is_stopped());
    assert_eq!(lookup_strings(&result.finish()), ["omega", "alpha", "beta"]);

    struct ShortFirst;
    impl LookupElementWeigher for ShortFirst {
        fn id(&self) -> &str {
            "short"
        }

        fn weigh(&self, element: &LookupElement, _matcher: &CamelHumpMatcher) -> f64 {
            element.lookup_string().len() as f64
        }
    }
    let sorter =
        CompletionSorter::default_sorter().weigh_before("priority", vec![Arc::new(ShortFirst)]);
    assert_eq!(
        sorter.weigher_ids().collect::<Vec<_>>(),
        ["middleMatching", "short", "priority", "prefix"]
    );
    let mut result = CompletionResultSet::new("").with_relevance_sorter(sorter);
    result.add_element(LookupElement::create("longer").with_priority(10.0));
    result.add_element(LookupElement::create("abc"));
    assert_eq!(lookup_strings(&result.finish()), ["abc", "longer"]);
}

struct KeywordProvider(&'static [&'static str]);

impl CompletionProvider for KeywordProvider {
    fn add_completion_variants(
        &self,
        _db: &RoverDb,
        _parameters: &CompletionParameters,
        _context: &rover_syntax::pattern::ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        for keyword in self.0 {
            result.add_element(LookupElement::create(*keyword).bold());
        }
        result.stop_here();
    }
}

struct TestContributor(CompletionProviders);

impl CompletionContributor for TestContributor {
    fn fill_completion_variants(
        &self,
        db: &RoverDb,
        parameters: &CompletionParameters,
        result: &mut CompletionResultSet,
    ) {
        self.0.fill_completion_variants(db, parameters, result);
    }
}

#[test]
fn completion_contributors_run_matching_providers() {
    let db = RoverDb::new();
    let file_id = add_file(&db, "/main.rs", "fn main() { lo }\n");
    let root = db.rust_syntax(file_id).unwrap();
    let position: SyntaxToken = find_element_at(&root, offset(13)).unwrap();
    assert_eq!(position.text(), "lo");
    assert_eq!(find_prefix(&position, offset(14)), "lo");

    let mut providers = CompletionProviders::new();
    providers.extend(
        Some(CompletionType::Smart),
        rover_syntax::pattern::psi_element(),
        Arc::new(KeywordProvider(&["local"])),
    );
    providers.extend(
        None,
        rover_syntax::pattern::psi_element(),
        Arc::new(KeywordProvider(&["loop", "let"])),
    );
    providers.extend(
        None,
        rover_syntax::pattern::psi_element(),
        Arc::new(KeywordProvider(&["long"])),
    );
    let contributor = TestContributor(providers);
    let parameters = CompletionParameters {
        position,
        original_file: root,
        offset: offset(14),
        completion_type: CompletionType::Basic,
        invocation_count: 1,
        out_of_scope_items_limit: None,
    };
    assert!(!parameters.is_auto_popup());
    let results = collect_completions(&db, &[&contributor], &parameters, "lo");
    assert_eq!(lookup_strings(&results), ["loop"]);
    assert!(results[0].element.is_bold());
}

#[test]
fn insert_lookup_element_runs_insert_handler() {
    let db = RoverDb::new();
    let mut editor = Editor::new(FileId(0), "fn main() { fo }");
    editor.move_caret_to_offset(offset(14));
    let item = LookupElement::create("foo").with_insert_handler(
        |ctx: &mut InsertionContext<'_>, _: &LookupElement| {
            let end = ctx.selection_end_offset();
            ctx.editor.insert_string(end, "()").unwrap();
            assert_eq!(ctx.selection_end_offset(), offset(17));
            assert_eq!(ctx.start_offset(), offset(12));
            ctx.editor.move_caret_relatively(1);
        },
    );
    insert_lookup_element(&db, &mut editor, &item, offset(12), NORMAL_SELECT_CHAR).unwrap();
    assert_eq!(editor.text(), "fn main() { foo() }");
    assert_eq!(editor.caret_offset(), offset(16));

    let mut editor = Editor::new(FileId(0), "x.fobar");
    editor.move_caret_to_offset(offset(4));
    insert_lookup_element(
        &db,
        &mut editor,
        &LookupElement::create("foo"),
        offset(2),
        REPLACE_SELECT_CHAR,
    )
    .unwrap();
    assert_eq!(editor.text(), "x.foo");
    assert_eq!(editor.caret_offset(), offset(5));

    let mut editor = Editor::new(FileId(0), "x.fo");
    editor.move_caret_to_offset(offset(4));
    insert_lookup_element(
        &db,
        &mut editor,
        &LookupElement::create("foo"),
        offset(2),
        '.',
    )
    .unwrap();
    assert_eq!(editor.text(), "x.foo.");
    assert_eq!(editor.caret_offset(), offset(6));
}

#[test]
fn prefix_matcher_matches_camel_humps() {
    let matcher = MinusculeMatcher::new("*fb", MatchingMode::IgnoreCase, "");
    assert!(matcher.matches("FooBar"));
    assert!(matcher.matches("foo_bar"));
    assert!(!matcher.matches("fabric"));
    let matcher = MinusculeMatcher::new("CU", MatchingMode::MatchCase, "");
    assert_eq!(
        matcher.match_fragments("CurrentUser"),
        Some(vec![
            MatchedFragment { start: 0, end: 1 },
            MatchedFragment { start: 7, end: 8 }
        ])
    );
    assert!(!matcher.matches("cu"));

    let matcher = CamelHumpMatcher::new("foo", true);
    assert!(matcher.matching_degree("foo") > matcher.matching_degree("foo_bar"));
    assert!(matcher.matching_degree("foo_bar") > matcher.matching_degree("xfoo"));
    assert!(matcher.is_start_match("foo_bar"));
    assert!(!matcher.is_start_match("xfoo"));
    assert!(matcher.is_start_match_any(["_foo"]));
}

#[test]
fn editor_moves_caret_selection_and_markers() {
    let mut editor = Editor::new(FileId(0), "let x = 1;");
    editor.move_caret_to_offset(offset(4));
    editor.set_selection(offset(8), offset(9));
    let marker = editor.create_range_marker(range(4, 5));
    let greedy = editor.add_range_marker(RangeMarker::new(range(4, 5)).greedy(true, true));
    editor.insert_string(offset(4), "mut ").unwrap();
    assert_eq!(editor.text(), "let mut x = 1;");
    assert_eq!(editor.caret_offset(), offset(4));
    assert_eq!(editor.selected_text(), Some("1"));
    assert_eq!(editor.marker_range(marker), Some(range(8, 9)));
    assert_eq!(editor.marker_range(greedy), Some(range(4, 9)));

    editor.move_caret_relatively(100);
    assert_eq!(editor.caret_offset(), offset(14));
    editor.delete_string(range(3, 10)).unwrap();
    assert_eq!(editor.text(), "let= 1;");
    assert_eq!(editor.marker_range(marker), None);
    assert_eq!(editor.caret_offset(), offset(7));

    let mut edit = TextEdit::builder();
    edit.insert(offset(0), "/* */ ");
    edit.replace(range(5, 6), "42");
    editor.apply_edit(&edit.finish().unwrap()).unwrap();
    assert_eq!(editor.text(), "/* */ let= 42;");
    assert_eq!(editor.selected_text(), Some("42"));
}

#[test]
fn editor_runs_inline_templates() {
    let mut editor = Editor::new(FileId(0), "let x = 1; foo(x); bar(x);");
    let results = Arc::new(Mutex::new(Vec::new()));
    let recorded = results.clone();
    let template = InlineTemplate {
        range: range(0, 26),
        segments: vec![
            TemplateSegment {
                range: range(4, 5),
                variable: SmolStr::new("name"),
                expression: TemplateExpression::Constant("value".to_owned()),
                always_stop_at: true,
            },
            TemplateSegment {
                range: range(15, 16),
                variable: SmolStr::new("name_0"),
                expression: TemplateExpression::Variable(SmolStr::new("name")),
                always_stop_at: false,
            },
            TemplateSegment {
                range: range(23, 24),
                variable: SmolStr::new("name_1"),
                expression: TemplateExpression::Variable(SmolStr::new("name")),
                always_stop_at: false,
            },
        ],
    };
    editor
        .run_template(
            template,
            vec![Box::new(move |result| {
                recorded.lock().unwrap().push(result)
            })],
        )
        .unwrap();
    assert_eq!(editor.text(), "let value = 1; foo(value); bar(value);");
    assert_eq!(editor.selected_text(), Some("value"));
    assert_eq!(editor.template_state().unwrap().current_variable(), "name");
    assert_eq!(
        editor.template_linked_ranges(),
        [range(4, 9), range(19, 24), range(31, 36)]
    );

    editor.type_text("y").unwrap();
    assert_eq!(editor.text(), "let y = 1; foo(y); bar(y);");
    assert_eq!(editor.template_variable_value("name"), Some("y"));
    editor.type_text("z").unwrap();
    assert_eq!(editor.text(), "let yz = 1; foo(yz); bar(yz);");
    assert_eq!(editor.caret_offset(), offset(6));

    editor.template_next_tab();
    assert!(editor.template_state().is_none());
    assert_eq!(editor.caret_offset(), offset(29));
    assert_eq!(*results.lock().unwrap(), [TemplateResult::Finished]);
}

#[test]
fn editor_ext_targets_original_editor_of_macro_expansions() {
    let db = RoverDb::new();
    let file_id = add_file(&db, "/main.rs", "fn foo() {}\n");
    let copy_id = add_file(&db, "/copy.rs", "fn foo() {}\n");
    let original_file = RsFileBase::from_file_id(&db, file_id).unwrap();
    let original_editor = Editor::for_file(&db, file_id).unwrap();
    let mut editor = Editor::new_inside_macro_expansion(
        db.document(copy_id).unwrap(),
        original_file,
        original_editor,
    );

    let in_original = functions(&db, file_id).remove(0);
    let in_copy = functions(&db, copy_id).remove(0);
    editor.move_caret_to_offset_with_context(&db, &in_original, offset(3));
    assert_eq!(editor.caret_offset(), offset(0));
    assert_eq!(
        editor
            .macro_expansion_context()
            .unwrap()
            .original_editor
            .caret_offset(),
        offset(3)
    );
    editor.set_selection_with_context(&db, &in_copy, offset(3), offset(6));
    assert_eq!(editor.selected_text(), Some("foo"));

    editor.show_error_hint("Cannot perform refactoring");
    assert!(editor.error_hints().is_empty());
    let original = editor
        .take_macro_expansion_context()
        .unwrap()
        .original_editor;
    assert_eq!(
        original.error_hints(),
        [ErrorHint {
            text: "Cannot perform refactoring".to_owned(),
            position: None,
        }]
    );
}

#[test]
fn action_context_commits_editor_and_transaction() {
    let db = RoverDb::new();
    let file_id = add_file(&db, "/main.rs", "fn main() {}");
    let mut editor = Editor::for_file(&db, file_id).unwrap();
    editor.move_caret_to_offset(offset(12));
    editor.insert_string(offset(0), "pub ").unwrap();
    let mut ctx = ActionContext::new(&db).with_editor(&mut editor);
    ctx.transaction
        .add_file_edit(file_id, TextEdit::insert(offset(12), "\n"))
        .unwrap();
    ctx.commit().unwrap();
    assert_eq!(&*db.file_text(file_id).unwrap(), "pub fn main() {}\n");
    ctx.editor()
        .unwrap()
        .insert_string(offset(0), "// main\n")
        .unwrap();
    let edit = ctx.finish().unwrap();
    assert_eq!(
        edit.text_edit(file_id).unwrap().apply("fn main() {}"),
        "// main\npub fn main() {}\n"
    );
    assert_eq!(editor.text(), "// main\npub fn main() {}\n");
    assert_eq!(editor.caret_offset(), offset(24));
}

struct FnIntention;

impl RsElementBaseIntentionAction for FnIntention {
    type Ctx = TextRange;

    fn text(&self) -> String {
        "Rename function".to_owned()
    }

    fn family_name(&self) -> String {
        "Rename".to_owned()
    }

    fn text_for(&self, ctx: &TextRange) -> String {
        format!("Rename function at {}", u32::from(ctx.start()))
    }

    fn find_applicable_context(
        &self,
        _db: &RoverDb,
        _editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<TextRange> {
        (element.text() == "foo").then(|| element.text_range())
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: TextRange) {
        let editor = ctx.editor().unwrap();
        editor.replace_string(applicable, "bar").unwrap();
    }
}

#[test]
fn element_intentions_find_context_at_caret() {
    let db = RoverDb::new();
    let file_id = add_file(&db, "/main.rs", "fn foo() {}");
    let root = db.rust_syntax(file_id).unwrap();
    let mut editor = Editor::for_file(&db, file_id).unwrap();
    editor.move_caret_to_offset(offset(6));
    let intention: &dyn IntentionAction = &FnIntention;
    let applicable = find_applicable_intention(&db, &editor, &root, intention).unwrap();
    assert_eq!(applicable.text(), "Rename function at 3");
    let mut ctx = ActionContext::new(&db).with_editor(&mut editor);
    intention.invoke(&mut ctx, applicable);
    let edit = ctx.finish().unwrap();
    assert_eq!(
        edit.text_edit(file_id).unwrap().apply("fn foo() {}"),
        "fn bar() {}"
    );

    editor.move_caret_to_offset(offset(9));
    assert!(find_applicable_intention(&db, &editor, &root, intention).is_none());
}

#[test]
fn mock_refactoring_ui_answers_typed_hooks() {
    let input = ExtractFunctionInput {
        name: "extracted".to_owned(),
        visibility: FunctionVisibility::Public,
        parameters: Vec::new(),
    };
    let mut ui = MockRefactoringUi::new()
        .respond(RefactoringUserInput::ExtractFunction(input.clone()))
        .cancel()
        .respond(RefactoringUserInput::ExtractStructFields(
            ExtractStructFieldsInput {
                name: "Fields".to_owned(),
            },
        ))
        .with_responder(|data| match data {
            RefactoringPrepareData::ExpressionChooser(chooser) => {
                let selected = chooser
                    .candidates
                    .iter()
                    .find(|it| it.label.starts_with("Replace all"))?
                    .id;
                Some(RefactoringUserInput::ExpressionChooser(
                    ExpressionChooserInput { selected },
                ))
            }
            _ => None,
        });
    let data = ExtractFunctionData {
        suggested_name: String::new(),
        visibility: FunctionVisibility::Private,
        parameters: Vec::new(),
        signature_preview: "fn ()".to_owned(),
    };
    assert_eq!(ui.extract_function(data.clone()), Some(input));
    assert_eq!(ui.extract_function(data), None);
    assert_eq!(ui.change_signature(change_signature_data()), None);
    assert_eq!(
        ui.choose_occurrences("Multiple occurrences found".to_owned(), 3),
        Some(ReplaceChoice::All)
    );
    assert_eq!(
        ui.select_members(MemberChooserData {
            title: "Generate".to_owned(),
            parent_name: "S".to_owned(),
            parent_icon_kind: None,
            allow_empty_selection: false,
            members: Vec::new(),
        }),
        Some(Vec::new())
    );
    assert!(!ui.has_pending_responses());
    assert_eq!(ui.requests().len(), 4);
    assert_eq!(ui.requests()[2].kind_name(), "changeSignature");
    match &ui.requests()[3] {
        RefactoringPrepareData::ExpressionChooser(chooser) => {
            assert_eq!(chooser.step, ExpressionChooserStep::Occurrences);
            assert_eq!(chooser.candidates[1].label, "Replace all 3 occurrences");
        }
        other => panic!("unexpected request {other:?}"),
    }
}

fn change_signature_data() -> ChangeSignatureData {
    ChangeSignatureData {
        name: "foo".to_owned(),
        visibility: String::new(),
        allows_visibility_change: true,
        visibility_hints: vec![String::new(), "pub".to_owned()],
        return_type: String::new(),
        is_async: false,
        is_unsafe: false,
        parameters: vec![ChangeSignatureParameter {
            old_index: Some(0),
            pattern: "a".to_owned(),
            ty: "i32".to_owned(),
            default_value: String::new(),
        }],
        signature_preview: "fn foo(a: i32)".to_owned(),
    }
}

#[test]
#[should_panic(expected = "no mock response for a `memberChooser` refactoring step")]
fn mock_refactoring_ui_requires_responses() {
    let mut ui = MockRefactoringUi::new();
    ui.choose_trait_members(MemberChooserData {
        title: "Implement members".to_owned(),
        parent_name: "T".to_owned(),
        parent_icon_kind: None,
        allow_empty_selection: true,
        members: vec![MemberChooserItem {
            id: 0,
            label: "fn f()".to_owned(),
            icon_kind: None,
            selected_by_default: true,
        }],
    });
}

struct ExtractFieldsHandler;

impl RefactoringHandler for ExtractFieldsHandler {
    fn is_available_on_element_in_editor_and_file(
        &self,
        _db: &RoverDb,
        element: &SyntaxToken,
        _editor: &Editor,
        _file: &RsFileBase,
    ) -> bool {
        element.text() == "S"
    }

    fn invoke(&self, ctx: &mut RefactoringContext<'_>) {
        let Some(name) = ctx
            .ui
            .select_struct_name(ExtractStructFieldsData::default())
        else {
            return;
        };
        let conflict = RefactoringConflict::new(format!("Struct `{name}` already exists"));
        if !ctx.check_conflicts(vec![conflict]) {
            return;
        }
        let end = ctx.editor.document().len();
        ctx.editor
            .insert_string(end, &format!("\nstruct {name};"))
            .unwrap();
        ctx.editor.move_caret_to_offset(end + offset(8));
        let file_id = ctx.editor.file_id();
        ctx.transaction
            .add_file_edit(file_id, TextEdit::insert(offset(0), "// generated\n"))
            .unwrap();
    }
}

#[test]
fn refactoring_handlers_produce_plans() {
    let db = RoverDb::new();
    let file_id = add_file(&db, "/main.rs", "struct S;");
    let file = RsFileBase::from_file_id(&db, file_id).unwrap();
    let root = db.rust_syntax(file_id).unwrap();
    let handler = ExtractFieldsHandler;

    let mut editor = Editor::for_file(&db, file_id).unwrap();
    let element = find_element_at(&root, offset(7)).unwrap();
    assert!(handler.is_available_on_element_in_editor_and_file(&db, &element, &editor, &file));
    let mut ui = MockRefactoringUi::new()
        .respond(RefactoringUserInput::ExtractStructFields(
            ExtractStructFieldsInput {
                name: "Fields".to_owned(),
            },
        ))
        .ignoring_conflicts();
    let ctx = RefactoringContext::new(&db, &mut editor, file.clone(), &mut ui);
    let plan = run_refactoring(&handler, ctx).unwrap();
    assert_eq!(
        plan.edit.text_edit(file_id).unwrap().apply("struct S;"),
        "// generated\nstruct S;\nstruct Fields;"
    );
    assert_eq!(
        plan.caret,
        Some(FilePosition {
            file_id,
            offset: offset(17)
        })
    );
    assert!(plan.conflicts.is_empty());
    assert_eq!(ui.shown_conflicts().len(), 1);

    let mut editor = Editor::for_file(&db, file_id).unwrap();
    let mut ui = MockRefactoringUi::new().respond(RefactoringUserInput::ExtractStructFields(
        ExtractStructFieldsInput {
            name: "Fields".to_owned(),
        },
    ));
    let ctx = RefactoringContext::new(&db, &mut editor, file.clone(), &mut ui);
    let mut plan = run_refactoring(&handler, ctx).unwrap();
    assert!(plan.edit.is_empty());
    assert_eq!(
        plan.conflicts,
        [RefactoringConflict::new("Struct `Fields` already exists")]
    );
    plan.create_file(VfsPath::new_memory("/fields.rs"), "struct Fields;");
    assert_eq!(plan.edit.file_system_edits.len(), 1);
}

#[test]
fn refactoring_protocol_serializes_to_the_documented_schema() {
    let data = RefactoringPrepareData::ExtractStructFields(ExtractStructFieldsData {
        suggested_name: "Foo".to_owned(),
    });
    assert_eq!(
        serde_json::to_value(&data).unwrap(),
        json!({ "kind": "extractStructFields", "suggestedName": "Foo" })
    );
    let data = RefactoringPrepareData::ChangeSignature(change_signature_data());
    let value = serde_json::to_value(&data).unwrap();
    assert_eq!(value["kind"], "changeSignature");
    assert_eq!(value["allowsVisibilityChange"], true);
    assert_eq!(value["parameters"][0]["oldIndex"], 0);
    assert_eq!(
        serde_json::from_value::<RefactoringPrepareData>(value).unwrap(),
        data
    );

    let params: RefactoringPrepareParams = serde_json::from_value(json!({
        "kind": "introduceVariable",
        "textDocument": { "uri": "file:///main.rs" },
        "selection": { "start": { "line": 0, "character": 1 }, "end": { "line": 0, "character": 4 } },
    }))
    .unwrap();
    assert_eq!(params.kind, RefactoringKind::IntroduceVariable);
    assert_eq!(params.selection.end.character, 4);
    assert!(params.file_uris.is_empty());

    let params: RefactoringApplyParams = serde_json::from_value(json!({
        "sessionId": "1",
        "input": { "kind": "inline", "mode": "inlineThisOnly" },
    }))
    .unwrap();
    assert_eq!(
        params.input,
        RefactoringUserInput::Inline(InlineInput {
            mode: InlineMode::InlineThisOnly
        })
    );
    assert!(!params.force_ignore_conflicts);

    let result = RefactoringApplyResult::conflicts(&[RefactoringConflict::new("conflict")]);
    assert_eq!(
        serde_json::to_value(&result).unwrap(),
        json!({
            "status": "conflicts",
            "nextStep": null,
            "conflicts": ["conflict"],
            "nextSelection": null,
            "linkedEditRanges": [],
            "error": null,
        })
    );
    let error = RefactoringPrepareResult::Error {
        error: "not applicable".to_owned(),
    };
    assert_eq!(
        serde_json::to_value(&error).unwrap(),
        json!({ "error": "not applicable" })
    );
    let ready: RefactoringPrepareResult = serde_json::from_value(json!({
        "sessionId": "7",
        "data": { "kind": "cargoNewCrate", "parentDir": "/ws" },
    }))
    .unwrap();
    assert!(
        matches!(ready, RefactoringPrepareResult::Ready { session_id, .. } if session_id == "7")
    );

    let line_index = rover_base::text::LineIndex::new("ab\ncd");
    assert_eq!(
        LspRange::from_text_range(&line_index, range(1, 4)),
        Some(LspRange {
            start: LspPosition {
                line: 0,
                character: 1
            },
            end: LspPosition {
                line: 1,
                character: 1
            },
        })
    );
}

mod fmt {
    use std::sync::Arc;

    use rover_base::text::{TextRange, TextSize};
    use rover_syntax::green::RawSyntaxKind;
    use rover_syntax::token_set::TokenSet;

    use crate::framework::formatting::*;

    pub const WORD: RawSyntaxKind = RawSyntaxKind(1);
    pub const LBRACE: RawSyntaxKind = RawSyntaxKind(2);
    pub const RBRACE: RawSyntaxKind = RawSyntaxKind(3);
    pub const SEMI: RawSyntaxKind = RawSyntaxKind(4);
    pub const LPAREN: RawSyntaxKind = RawSyntaxKind(5);
    pub const RPAREN: RawSyntaxKind = RawSyntaxKind(6);
    pub const COMMA: RawSyntaxKind = RawSyntaxKind(7);
    pub const ROOT: RawSyntaxKind = RawSyntaxKind(10);
    pub const BLOCK: RawSyntaxKind = RawSyntaxKind(11);
    pub const STMT: RawSyntaxKind = RawSyntaxKind(12);
    pub const ARGS: RawSyntaxKind = RawSyntaxKind(13);

    /// A syntax tree of a tiny language: statements of words ending with `;`, `{}` blocks and
    /// `()` argument lists.
    #[derive(Debug)]
    pub struct Tree {
        kind: RawSyntaxKind,
        range: TextRange,
        children: Vec<Arc<Tree>>,
    }

    fn lex(text: &str) -> Vec<(RawSyntaxKind, TextRange)> {
        let mut tokens = Vec::new();
        let mut chars = text.char_indices().peekable();
        while let Some((start, c)) = chars.next() {
            let kind = match c {
                '{' => LBRACE,
                '}' => RBRACE,
                ';' => SEMI,
                '(' => LPAREN,
                ')' => RPAREN,
                ',' => COMMA,
                c if c.is_whitespace() => continue,
                _ => {
                    let mut end = start + c.len_utf8();
                    while let Some(&(i, c)) = chars.peek() {
                        if c.is_alphanumeric() || c == '_' {
                            end = i + c.len_utf8();
                            chars.next();
                        } else {
                            break;
                        }
                    }
                    tokens.push((WORD, range(start, end)));
                    continue;
                }
            };
            tokens.push((kind, range(start, start + 1)));
        }
        tokens
    }

    fn range(start: usize, end: usize) -> TextRange {
        TextRange::new(TextSize::new(start as u32), TextSize::new(end as u32))
    }

    fn node(kind: RawSyntaxKind, children: Vec<Arc<Tree>>) -> Arc<Tree> {
        let range = children
            .iter()
            .map(|it| it.range)
            .reduce(TextRange::cover)
            .expect("nodes are not empty");
        Arc::new(Tree {
            kind,
            range,
            children,
        })
    }

    fn leaf(token: (RawSyntaxKind, TextRange)) -> Arc<Tree> {
        Arc::new(Tree {
            kind: token.0,
            range: token.1,
            children: Vec::new(),
        })
    }

    pub fn parse(text: &str) -> Arc<Tree> {
        let tokens = lex(text);
        let mut pos = 0;
        let statements = parse_statements(&tokens, &mut pos);
        Arc::new(Tree {
            kind: ROOT,
            range: range(0, text.len()),
            children: statements,
        })
    }

    fn parse_statements(tokens: &[(RawSyntaxKind, TextRange)], pos: &mut usize) -> Vec<Arc<Tree>> {
        let mut statements = Vec::new();
        let mut current = Vec::new();
        while let Some(&token) = tokens.get(*pos) {
            match token.0 {
                RBRACE => break,
                LBRACE => {
                    *pos += 1;
                    let mut children = vec![leaf(token)];
                    children.extend(parse_statements(tokens, pos));
                    if let Some(&close) = tokens.get(*pos) {
                        children.push(leaf(close));
                        *pos += 1;
                    }
                    current.push(node(BLOCK, children));
                    statements.push(node(STMT, std::mem::take(&mut current)));
                }
                LPAREN => {
                    let mut children = vec![leaf(token)];
                    *pos += 1;
                    while let Some(&inner) = tokens.get(*pos) {
                        children.push(leaf(inner));
                        *pos += 1;
                        if inner.0 == RPAREN {
                            break;
                        }
                    }
                    current.push(node(ARGS, children));
                }
                SEMI => {
                    current.push(leaf(token));
                    *pos += 1;
                    statements.push(node(STMT, std::mem::take(&mut current)));
                }
                _ => {
                    current.push(leaf(token));
                    *pos += 1;
                }
            }
        }
        if !current.is_empty() {
            statements.push(node(STMT, current));
        }
        statements
    }

    pub struct Style {
        pub spacing: SpacingBuilder,
        pub align_args: bool,
        pub wrap_args: Option<WrapType>,
    }

    impl Style {
        pub fn new(settings: &CommonCodeStyleSettings) -> Style {
            let spacing = SpacingBuilder::new(settings)
                .after_inside(LBRACE, BLOCK)
                .parent_dependent_lf_spacing(1, 1, true, 0)
                .before_inside(RBRACE, BLOCK)
                .parent_dependent_lf_spacing(1, 1, true, 0)
                .between(STMT, STMT)
                .spacing(1, 1, 1, true, 1)
                .before(SEMI)
                .spaces(0)
                .before(ARGS)
                .spaces(0)
                .after(LPAREN)
                .spaces(0)
                .before(RPAREN)
                .spaces(0)
                .after(COMMA)
                .spaces(1)
                .before(COMMA)
                .spaces(0)
                .before(BLOCK)
                .spaces(1)
                .between(TokenSet::new(&[WORD]), WORD)
                .spaces(1);
            Style {
                spacing,
                align_args: false,
                wrap_args: None,
            }
        }
    }

    pub struct TestBlock {
        pub tree: Arc<Tree>,
        pub style: Arc<Style>,
        pub indent: Option<Indent>,
        pub alignment: Option<Alignment>,
        pub wrap: Option<Wrap>,
    }

    impl TestBlock {
        pub fn root(tree: Arc<Tree>, style: Style) -> TestBlock {
            TestBlock {
                tree,
                style: Arc::new(style),
                indent: Some(Indent::none()),
                alignment: None,
                wrap: None,
            }
        }
    }

    impl Block for TestBlock {
        fn text_range(&self) -> TextRange {
            self.tree.range
        }

        fn node_kind(&self) -> Option<RawSyntaxKind> {
            Some(self.tree.kind)
        }

        fn sub_blocks(&self) -> Vec<Box<dyn Block>> {
            let alignment = Alignment::create();
            let wrap = self.style.wrap_args.map(|kind| Wrap::create(kind, false));
            self.tree
                .children
                .iter()
                .map(|child| {
                    let in_args = self.tree.kind == ARGS && child.kind == WORD;
                    let indent = match self.tree.kind {
                        BLOCK if child.kind != LBRACE && child.kind != RBRACE => Indent::normal(),
                        _ => Indent::none(),
                    };
                    Box::new(TestBlock {
                        tree: child.clone(),
                        style: self.style.clone(),
                        indent: Some(indent),
                        alignment: (in_args && self.style.align_args).then(|| alignment.clone()),
                        wrap: if in_args { wrap.clone() } else { None },
                    }) as Box<dyn Block>
                })
                .collect()
        }

        fn wrap(&self) -> Option<Wrap> {
            self.wrap.clone()
        }

        fn indent(&self) -> Option<Indent> {
            self.indent
        }

        fn alignment(&self) -> Option<Alignment> {
            self.alignment.clone()
        }

        fn spacing(&self, child1: Option<&dyn Block>, child2: &dyn Block) -> Option<Spacing> {
            self.style.spacing.spacing(self, child1, child2)
        }

        fn child_attributes(&self, _new_child_index: usize) -> ChildAttributes {
            let indent = if self.tree.kind == BLOCK {
                Indent::normal()
            } else {
                Indent::none()
            };
            ChildAttributes::new(Some(indent), None)
        }

        fn is_incomplete(&self) -> bool {
            self.tree.kind == BLOCK && self.tree.children.last().is_none_or(|it| it.kind != RBRACE)
        }

        fn is_leaf(&self) -> bool {
            self.tree.children.is_empty()
        }
    }
}

fn reformat_with(
    text: &str,
    settings: &CommonCodeStyleSettings,
    configure: impl FnOnce(&mut fmt::Style),
) -> String {
    let mut style = fmt::Style::new(settings);
    configure(&mut style);
    let root = fmt::TestBlock::root(fmt::parse(text), style);
    format_file(&root, text, settings).apply(text)
}

fn reformat(text: &str) -> String {
    reformat_with(text, &CommonCodeStyleSettings::default(), |_| {})
}

#[test]
fn formatting_applies_spacing_and_indents() {
    assert_eq!(reformat("fn  f ( ) {a;b ;}"), "fn f() {\n    a;\n    b;\n}");
    assert_eq!(
        reformat("fn f() {\n  a;\n        b;\n}"),
        "fn f() {\n    a;\n    b;\n}"
    );
    assert_eq!(reformat("x {  a  }"), "x { a }");
    assert_eq!(reformat("x { a;\nb; }"), "x {\n    a;\n    b;\n}");
    assert_eq!(reformat("a;\n\n\n\nb;"), "a;\n\nb;");
    assert_eq!(
        reformat("f() {\ng {\nh;\n}\n}"),
        "f() {\n    g {\n        h;\n    }\n}"
    );
}

#[test]
fn formatting_aligns_and_wraps() {
    let settings = CommonCodeStyleSettings::default();
    let aligned = |text: &str| reformat_with(text, &settings, |style| style.align_args = true);
    assert_eq!(aligned("foo(a,\nb,   c)"), "foo(a,\n    b, c)");
    assert_eq!(aligned("x;\n  foo(a,\n b)"), "x;\nfoo(a,\n    b)");

    let narrow = CommonCodeStyleSettings {
        right_margin: 10,
        ..CommonCodeStyleSettings::default()
    };
    let chopped = reformat_with("foo(aaaa, bbbb, cccc)", &narrow, |style| {
        style.align_args = true;
        style.wrap_args = Some(WrapType::ChopDownIfLong);
    });
    assert_eq!(chopped, "foo(aaaa,\n    bbbb,\n    cccc)");
    let short = reformat_with("f(a, b)", &narrow, |style| {
        style.wrap_args = Some(WrapType::ChopDownIfLong)
    });
    assert_eq!(short, "f(a, b)");
    let normal = reformat_with("foo(aaaa, bbbb, cccc)", &narrow, |style| {
        style.align_args = true;
        style.wrap_args = Some(WrapType::Normal);
    });
    assert_eq!(normal, "foo(aaaa,\n    bbbb,\n    cccc)");
}

#[test]
fn formatting_ranges_and_new_line_indent() {
    let settings = CommonCodeStyleSettings::default();
    let text = "a;\n      b;\n      c;";
    let root = fmt::TestBlock::root(fmt::parse(text), fmt::Style::new(&settings));
    let edit = format_ranges(&root, text, &[range(18, 20)], &settings);
    assert_eq!(edit.apply(text), "a;\n      b;\nc;");
    assert!(format_ranges(&root, text, &[], &settings).is_empty());

    let text = "fn f() {\n    a;\n}";
    let root = fmt::TestBlock::root(fmt::parse(text), fmt::Style::new(&settings));
    let model = FormattingModel::new(&root, text, &settings);
    assert_eq!(
        model.indent_for_new_line_at(offset(15)),
        IndentData::new(4, 0)
    );
    assert!(model.format(&[]).is_empty());

    let tabs = CommonCodeStyleSettings {
        indent_options: IndentOptions {
            use_tab_character: true,
            ..IndentOptions::default()
        },
        ..CommonCodeStyleSettings::default()
    };
    assert_eq!(
        reformat_with("f() {a;b;}", &tabs, |_| {}),
        "f() {\n\ta;\n\tb;\n}"
    );
}

#[test]
fn spacing_builder_matches_rules_in_order() {
    let settings = CommonCodeStyleSettings::default();
    let builder = SpacingBuilder::new(&settings)
        .between_inside(fmt::WORD, fmt::WORD, fmt::ARGS)
        .none()
        .around(fmt::WORD)
        .spaces(2)
        .before(fmt::SEMI)
        .line_break_in_code();
    let parent_range = range(0, 10);
    assert_eq!(
        builder.spacing_for_kinds(parent_range, fmt::ARGS, fmt::WORD, fmt::WORD),
        Some(Spacing::create_spacing(0, 0, 0, true, 2))
    );
    assert_eq!(
        builder.spacing_for_kinds(parent_range, fmt::STMT, fmt::WORD, fmt::SEMI),
        Some(Spacing::create_spacing(2, 2, 0, true, 2))
    );
    assert_eq!(
        builder.spacing_for_kinds(parent_range, fmt::STMT, fmt::SEMI, fmt::SEMI),
        Some(Spacing::create_spacing(1, 1, 1, true, 2))
    );
    assert_eq!(
        builder.spacing_for_kinds(parent_range, fmt::STMT, fmt::LBRACE, fmt::RBRACE),
        None
    );
}
