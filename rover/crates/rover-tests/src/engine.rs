//! [`RoverEngine`]: the harness hooks implemented with the Rover engine, the way the
//! intellij-rust test bases drive the IntelliJ platform.

mod attributes;
mod change_signature;
mod comment;
mod completion;
mod console;
mod dfa;
pub(crate) mod editing;
pub(crate) mod highlight;
mod highlight_usages;
#[cfg(test)]
mod incremental;
mod join_lines;
mod live_templates;
#[cfg(test)]
mod local_analysis;
mod mir_dataflow;
mod mir_pretty_printer;
mod move_element;
mod navigation;
mod paste;
mod postfix;
mod postfix_storage;
mod presentation;
mod project;
mod rainbow;
mod rename;
pub(crate) mod resolve;
mod run_configurations;
mod runconfig;
mod select_word;
mod ssr;
mod stubs;
mod suggested_refactoring;
mod tab_out;
mod text_occurrences;
mod todo;
mod toml_unresolved_reference;
pub(crate) mod types;
mod typing;
mod web_references;

use std::sync::Arc;

pub use editing::{can_move_files, move_files, rename, with_mock_trait_member_chooser};
pub use highlight::EXTERNAL_LINTER_PASS;

use rover_base::ids::FileId;
use rover_base::openapiext::Testmark;
use rover_base::text::{TextRange, TextSize};
use rover_base::vfs::VfsPath;
use rover_cargo::toolchain::CargoCommandLine;
use rover_core::utils::evaluation::ThreeValuedLogic;
use rover_db::RoverDb;
use rover_ide::framework::{
    Annotation, Editor, FoldingDescriptor, InlayHintKind, LineMarkerInfo, ParameterInfo,
    StructureViewElement,
};
use rover_ide::intentions::add_fmt_string_argument::CODE_FRAGMENT_TEXT;
use rover_ide::runconfig::buildtool::{BuildProgress, CargoBuildResult};
use rover_ide::runconfig::command::CargoCommandConfiguration;
use rover_ide::typing::paste::Transferable;
use rover_syntax::ptr::NodeKey;
use rover_syntax::red::SyntaxNode;
use rover_test_harness::fixture::TestFixture;
use rover_test_harness::hooks::{
    AdjustedElement, AdjustmentInfo, BuildViewEvent, CmtInfo, CodeVisionLens, CompletionOutcome,
    ConsoleFold, DocLinkContext, ExecutionOutcome, FoundUsage, HighlightRequest, HookResult,
    ItemWithAttrs, LivenessAtPathExpr, MacroExpansionScope, MirDataflowAnalysis,
    MultiResolvedReference, ParameterInfoHandlerKind, PostfixTemplateData, ProducerContext,
    RainbowHighlight, RefactoringRequest, ReferenceElement, ResolveOutcome,
    RunConfigurationContext, RunConfigurationProducerKind, SuggestedSignatureChange,
    TestEngineHooks, TodoItem, TypeReferenceTypes, TypeRenderMode, UsageViewContent,
};
use rover_test_harness::markers::HintMarker;

/// The Rover engine behind the harness hooks.
#[derive(Debug, Default)]
pub struct RoverEngine {
    _private: (),
}

impl RoverEngine {
    pub fn new() -> RoverEngine {
        RoverEngine::default()
    }
}

impl TestEngineHooks for RoverEngine {
    fn on_project_created(&self, fixture: &TestFixture) {
        project::on_project_created(fixture);
    }

    fn on_project_disposed(&self, fixture: &TestFixture) {
        project::on_project_disposed(fixture);
    }

    fn set_macro_expansion_enabled(&self, db: &RoverDb, enabled: bool) -> HookResult<()> {
        project::set_macro_expansion_enabled(db, enabled)
    }

    fn set_macro_expansion_scope(
        &self,
        db: &RoverDb,
        scope: MacroExpansionScope,
        cache_key: &str,
    ) -> HookResult<()> {
        project::set_macro_expansion_scope(db, scope, cache_key)
    }

    fn update_macro_expansions(&self, db: &RoverDb) -> HookResult<()> {
        project::update_macro_expansions(db)
    }

    fn exclude_from_index(&self, db: &RoverDb, path: &VfsPath) -> HookResult<()> {
        project::exclude_from_index(db, path)
    }

    fn expand_macro_at(&self, db: &RoverDb, file: FileId, offset: TextSize) -> HookResult<String> {
        project::expand_macro_at(db, file, offset)
    }

    fn macro_graph_walker_fragment_kinds(
        &self,
        db: &RoverDb,
        file: FileId,
        caret: TextSize,
    ) -> HookResult<Vec<String>> {
        project::macro_graph_walker_fragment_kinds(db, file, caret)
    }

    fn macro_graph_trace(&self, db: &RoverDb, file: FileId) -> HookResult<String> {
        project::macro_graph_trace(db, file)
    }

    fn macro_calls(&self, db: &RoverDb, file: FileId) -> HookResult<Vec<TextRange>> {
        project::macro_calls(db, file)
    }

    fn expand_macro_recursively(
        &self,
        db: &RoverDb,
        file: FileId,
        range: TextRange,
    ) -> HookResult<String> {
        project::expand_macro_recursively(db, file, range)
    }

    fn expand_macro_with_err(
        &self,
        db: &RoverDb,
        file: FileId,
        range: TextRange,
    ) -> HookResult<Result<(), String>> {
        project::expand_macro_with_err(db, file, range)
    }

    fn item_with_attrs(&self, db: &RoverDb, file: FileId) -> HookResult<ItemWithAttrs> {
        attributes::item_with_attrs(db, file)
    }

    fn resolve_at(
        &self,
        db: &RoverDb,
        file: FileId,
        offset: TextSize,
        follow_macro_expansions: bool,
    ) -> HookResult<ResolveOutcome> {
        resolve::resolve_at(db, file, offset, follow_macro_expansions)
    }

    fn resolve_reference_of(
        &self,
        db: &RoverDb,
        file: FileId,
        offset: TextSize,
        psi_class: &str,
        follow_macro_expansions: bool,
    ) -> HookResult<Option<ReferenceElement>> {
        resolve::resolve_reference_of(db, file, offset, psi_class, follow_macro_expansions)
    }

    fn multi_resolve_at(
        &self,
        db: &RoverDb,
        file: FileId,
        offset: TextSize,
        follow_macro_expansions: bool,
    ) -> HookResult<Option<MultiResolvedReference>> {
        resolve::multi_resolve_at(db, file, offset, follow_macro_expansions)
    }

    fn should_create_stub(&self, node: &SyntaxNode) -> HookResult<bool> {
        stubs::should_create_stub(node)
    }

    fn skip_child_processing_when_building_stubs(
        &self,
        parent: &SyntaxNode,
        node: &SyntaxNode,
    ) -> HookResult<bool> {
        stubs::skip_child_processing_when_building_stubs(parent, node)
    }

    fn web_reference_url_at(
        &self,
        db: &RoverDb,
        file: FileId,
        offset: TextSize,
    ) -> HookResult<Option<String>> {
        web_references::web_reference_url_at(db, file, offset)
    }

    fn named_element_at(
        &self,
        db: &RoverDb,
        file: FileId,
        offset: TextSize,
        follow_macro_expansions: bool,
    ) -> HookResult<Option<NodeKey>> {
        resolve::named_element_at(db, file, offset, follow_macro_expansions)
    }

    fn element_of_class_at(
        &self,
        db: &RoverDb,
        file: FileId,
        offset: TextSize,
        psi_class: &str,
        follow_macro_expansions: bool,
    ) -> HookResult<Option<NodeKey>> {
        resolve::element_of_class_at(db, file, offset, psi_class, follow_macro_expansions)
    }

    fn expr_type_at(
        &self,
        db: &RoverDb,
        file: FileId,
        offset: TextSize,
        follow_macro_expansions: bool,
    ) -> HookResult<Option<String>> {
        types::expr_type_at(db, file, offset, follow_macro_expansions)
    }

    fn expr_short_type_at(
        &self,
        db: &RoverDb,
        file: FileId,
        offset: TextSize,
    ) -> HookResult<Option<String>> {
        types::expr_short_type_at(db, file, offset)
    }

    fn type_reference_types_at(
        &self,
        db: &RoverDb,
        file: FileId,
        offset: TextSize,
        normalize: bool,
        mode: TypeRenderMode,
    ) -> HookResult<Option<TypeReferenceTypes>> {
        types::type_reference_types_at(db, file, offset, normalize, mode)
    }

    fn type_reference_needs_drop_at(
        &self,
        db: &RoverDb,
        file: FileId,
        offset: TextSize,
    ) -> HookResult<Option<ThreeValuedLogic>> {
        types::type_reference_needs_drop_at(db, file, offset)
    }

    fn type_reference_trait_object_region_at(
        &self,
        db: &RoverDb,
        file: FileId,
        offset: TextSize,
    ) -> HookResult<Option<Option<String>>> {
        types::type_reference_trait_object_region_at(db, file, offset)
    }

    fn adjustments_at(
        &self,
        db: &RoverDb,
        file: FileId,
        offset: TextSize,
        element: AdjustedElement,
    ) -> HookResult<Option<Vec<AdjustmentInfo>>> {
        types::adjustments_at(db, file, offset, element)
    }

    fn expr_cmt_at(
        &self,
        db: &RoverDb,
        file: FileId,
        offset: TextSize,
    ) -> HookResult<Option<Option<CmtInfo>>> {
        dfa::expr_cmt_at(db, file, offset)
    }

    fn liveness_at_path_expr(
        &self,
        db: &RoverDb,
        file: FileId,
        offset: TextSize,
    ) -> HookResult<Option<LivenessAtPathExpr>> {
        dfa::liveness_at_path_expr(db, file, offset)
    }

    fn inference_timestamps(
        &self,
        db: &RoverDb,
        file: FileId,
    ) -> HookResult<Vec<(String, std::time::Instant)>> {
        types::inference_timestamps(db, file)
    }

    fn def_map_timestamp(&self, db: &RoverDb, file: FileId) -> HookResult<i64> {
        resolve::def_map_timestamp(db, file)
    }

    fn inference_errors(&self, db: &RoverDb, file: FileId) -> HookResult<Vec<String>> {
        types::inference_errors(db, file)
    }

    fn control_flow_graph_dot(&self, db: &RoverDb, file: FileId) -> HookResult<Option<String>> {
        dfa::control_flow_graph_dot(db, file)
    }

    fn untypified_expressions(&self, db: &RoverDb, file: FileId) -> HookResult<Vec<String>> {
        types::untypified_expressions(db, file)
    }

    fn find_usages(
        &self,
        db: &RoverDb,
        file: FileId,
        offset: TextSize,
        dialog: Option<bool>,
    ) -> HookResult<Vec<FoundUsage>> {
        resolve::find_usages(db, file, offset, dialog)
    }

    fn usage_view(
        &self,
        db: &RoverDb,
        file: FileId,
        offset: TextSize,
        follow_macro_expansions: bool,
        dialog: Option<bool>,
    ) -> HookResult<UsageViewContent> {
        resolve::usage_view(db, file, offset, follow_macro_expansions, dialog)
    }

    fn highlight(
        &self,
        db: &RoverDb,
        file: FileId,
        request: &HighlightRequest,
    ) -> HookResult<Vec<Annotation>> {
        highlight::highlight(db, file, request)
    }

    fn rainbow_highlighting(
        &self,
        db: &RoverDb,
        file: FileId,
        colors_count: usize,
    ) -> HookResult<Vec<RainbowHighlight>> {
        rainbow::rainbow_highlighting(db, file, colors_count)
    }

    fn injected_fragments(&self, db: &RoverDb, file: FileId) -> HookResult<Vec<TextRange>> {
        highlight::injected_fragments(db, file)
    }

    fn highlight_code_fragment(
        &self,
        db: &RoverDb,
        file: FileId,
        offset: TextSize,
        constructor: &str,
        text: &str,
        request: &HighlightRequest,
    ) -> HookResult<Vec<Annotation>> {
        highlight::highlight_code_fragment(db, file, offset, constructor, text, request)
    }

    fn available_intentions(
        &self,
        db: &RoverDb,
        editor: &Editor,
        request: &HighlightRequest,
    ) -> HookResult<Vec<String>> {
        highlight::available_intentions(db, editor, request)
    }

    fn apply_intention(
        &self,
        db: &RoverDb,
        editor: &mut Editor,
        request: &HighlightRequest,
        name: &str,
    ) -> HookResult<Option<String>> {
        highlight::apply_intention(db, editor, request, name)
    }

    fn highlight_allowing_modifications(
        &self,
        db: &RoverDb,
        editor: &mut Editor,
        request: &HighlightRequest,
    ) -> HookResult<()> {
        highlight::highlight_allowing_modifications(db, editor, request)
    }

    fn is_intention_available(
        &self,
        db: &RoverDb,
        editor: &Editor,
        intention: &str,
    ) -> HookResult<bool> {
        highlight::is_intention_available(db, editor, intention)
    }

    fn invoke_intention(
        &self,
        db: &RoverDb,
        editor: &mut Editor,
        intention: &str,
    ) -> HookResult<Option<String>> {
        highlight::invoke_intention(db, editor, intention)
    }

    fn set_add_fmt_string_argument_text(&self, text: &str) -> HookResult<()> {
        *CODE_FRAGMENT_TEXT.lock() = text.to_owned();
        Ok(())
    }

    fn complete(
        &self,
        db: &RoverDb,
        editor: &mut Editor,
        invocation_count: u32,
        auto_insert_single: bool,
    ) -> HookResult<CompletionOutcome> {
        tab_out::track_changes(db, editor, |editor| {
            completion::complete(db, editor, invocation_count, auto_insert_single)
        })
    }

    fn select_completion(
        &self,
        db: &RoverDb,
        editor: &mut Editor,
        lookup_string: &str,
        completion_char: char,
    ) -> HookResult<()> {
        tab_out::track_changes(db, editor, |editor| {
            completion::select_completion(db, editor, lookup_string, completion_char)
        })
    }

    fn complete_in_console(
        &self,
        db: &RoverDb,
        editor: &mut Editor,
        previous_commands: &[String],
        invocation_count: u32,
        auto_insert_single: bool,
    ) -> HookResult<CompletionOutcome> {
        completion::complete_in_console(
            db,
            editor,
            previous_commands,
            invocation_count,
            auto_insert_single,
        )
    }

    fn complete_in_code_fragment(
        &self,
        db: &RoverDb,
        editor: &mut Editor,
        file: FileId,
        offset: TextSize,
        constructor: &str,
        invocation_count: u32,
        auto_insert_single: bool,
    ) -> HookResult<CompletionOutcome> {
        completion::complete_in_code_fragment(
            db,
            editor,
            file,
            offset,
            constructor,
            invocation_count,
            auto_insert_single,
        )
    }

    fn select_completion_in_console(
        &self,
        db: &RoverDb,
        editor: &mut Editor,
        previous_commands: &[String],
        lookup_string: &str,
        completion_char: char,
    ) -> HookResult<()> {
        completion::select_completion_in_console(
            db,
            editor,
            previous_commands,
            lookup_string,
            completion_char,
        )
    }

    fn reformat(
        &self,
        db: &RoverDb,
        editor: &mut Editor,
        range: Option<TextRange>,
    ) -> HookResult<()> {
        editing::reformat(db, editor, range)
    }

    fn before_document_saving(&self, db: &RoverDb, file: FileId) -> HookResult<()> {
        editing::before_document_saving(db, file)
    }

    fn set_line_comment_add_space(&self, db: &RoverDb, enabled: bool) -> HookResult<()> {
        comment::set_line_comment_add_space(db, enabled)
    }

    fn type_text(&self, db: &RoverDb, editor: &mut Editor, text: &str) -> HookResult<()> {
        typing::type_text(db, editor, text)
    }

    fn type_with_auto_popup(
        &self,
        db: &RoverDb,
        editor: &mut Editor,
        text: &str,
    ) -> HookResult<bool> {
        completion::type_with_auto_popup(db, editor, text)
    }

    fn matched_brace_offset(
        &self,
        _db: &RoverDb,
        editor: &Editor,
        forward: bool,
    ) -> HookResult<Option<TextSize>> {
        Ok(typing::matched_brace_offset(editor, forward))
    }

    fn is_editor_action_enabled(
        &self,
        db: &RoverDb,
        editor: &mut Editor,
        action_id: &str,
    ) -> HookResult<bool> {
        editing::is_editor_action_enabled(db, editor, action_id)
    }

    fn perform_editor_action(
        &self,
        db: &RoverDb,
        editor: &mut Editor,
        action_id: &str,
    ) -> HookResult<()> {
        editing::perform_editor_action(db, editor, action_id)
    }

    fn copy(&self, db: &RoverDb, editor: &mut Editor) -> HookResult<Transferable> {
        paste::copy(db, editor)
    }

    fn paste(&self, db: &RoverDb, editor: &mut Editor, contents: &Transferable) -> HookResult<()> {
        paste::paste(db, editor, contents)
    }

    fn is_postfix_template_applicable(
        &self,
        db: &RoverDb,
        editor: &Editor,
        template_class: &str,
        template_name: Option<&str>,
    ) -> HookResult<bool> {
        postfix::is_template_applicable(db, editor, template_class, template_name)
    }

    fn reload_postfix_template(
        &self,
        template: &PostfixTemplateData,
    ) -> HookResult<PostfixTemplateData> {
        postfix_storage::reload_template(template)
    }

    fn surrounders(&self, db: &RoverDb, editor: &Editor) -> HookResult<Vec<String>> {
        editing::surrounders(db, editor)
    }

    fn surround_with(&self, db: &RoverDb, editor: &mut Editor, surrounder: &str) -> HookResult<()> {
        editing::surround_with(db, editor, surrounder)
    }

    fn refactor(
        &self,
        db: &RoverDb,
        editor: &mut Editor,
        request: &RefactoringRequest,
    ) -> HookResult<()> {
        editing::refactor(db, editor, request)
    }

    fn suggested_refactoring(
        &self,
        db: &RoverDb,
        editor: &Editor,
        history: &[String],
    ) -> HookResult<Option<String>> {
        suggested_refactoring::suggested_refactoring(db, editor, history)
    }

    fn suggested_signature_change(
        &self,
        db: &RoverDb,
        editor: &Editor,
        history: &[String],
    ) -> HookResult<SuggestedSignatureChange> {
        suggested_refactoring::suggested_signature_change(db, editor, history)
    }

    fn perform_suggested_refactoring(
        &self,
        db: &RoverDb,
        editor: &mut Editor,
        history: &[String],
        new_parameter_values: Option<&[String]>,
    ) -> HookResult<()> {
        suggested_refactoring::perform_suggested_refactoring(
            db,
            editor,
            history,
            new_parameter_values,
        )
    }

    fn set_custom_postfix_templates(
        &self,
        db: &RoverDb,
        templates: &[PostfixTemplateData],
    ) -> HookResult<()> {
        postfix_storage::set_custom_templates(db, templates)
    }

    fn is_custom_postfix_template_applicable(
        &self,
        db: &RoverDb,
        editor: &Editor,
        key: &str,
    ) -> HookResult<bool> {
        postfix::is_custom_template_applicable(db, editor, key)
    }

    fn line_markers(&self, db: &RoverDb, file: FileId) -> HookResult<Vec<LineMarkerInfo>> {
        presentation::line_markers(db, file)
    }

    fn method_line_separators(
        &self,
        db: &RoverDb,
        file: FileId,
        show_method_separators: bool,
    ) -> HookResult<Vec<TextRange>> {
        presentation::method_line_separators(db, file, show_method_separators)
    }

    fn line_marker_browser_urls(
        &self,
        db: &RoverDb,
        file: FileId,
    ) -> HookResult<Vec<Option<String>>> {
        presentation::line_marker_browser_urls(db, file)
    }

    fn invoke_line_marker_navigation_handler(
        &self,
        db: &RoverDb,
        file: FileId,
        index: usize,
    ) -> HookResult<()> {
        presentation::invoke_line_marker_navigation_handler(db, file, index)
    }

    fn line_marker_rendered_impls(
        &self,
        db: &RoverDb,
        file: FileId,
        index: usize,
    ) -> HookResult<Vec<String>> {
        presentation::line_marker_rendered_impls(db, file, index)
    }

    fn inlay_hints(
        &self,
        db: &RoverDb,
        file: FileId,
        kind: InlayHintKind,
    ) -> HookResult<Vec<HintMarker>> {
        presentation::inlay_hints(db, file, kind)
    }

    fn chain_method_hints(
        &self,
        db: &RoverDb,
        file: FileId,
        show_same_consecutive_types: bool,
    ) -> HookResult<Vec<HintMarker>> {
        presentation::chain_method_hints(db, file, show_same_consecutive_types)
    }

    fn parameter_hints(
        &self,
        db: &RoverDb,
        file: FileId,
        smart: bool,
    ) -> HookResult<Vec<HintMarker>> {
        presentation::parameter_hints(db, file, smart)
    }

    fn code_vision(
        &self,
        db: &RoverDb,
        file: FileId,
        slow_usages: bool,
    ) -> HookResult<Vec<CodeVisionLens>> {
        presentation::code_vision(db, file, slow_usages)
    }

    fn vcs_code_vision(&self, db: &RoverDb, file: FileId) -> HookResult<Vec<CodeVisionLens>> {
        presentation::vcs_code_vision(db, file)
    }

    fn folding_regions(&self, db: &RoverDb, file: FileId) -> HookResult<Vec<FoldingDescriptor>> {
        presentation::folding_regions(db, file)
    }

    fn console_folds(&self, db: &RoverDb, text: &str) -> HookResult<Vec<ConsoleFold>> {
        console::console_folds(db, text)
    }

    fn structure_view(&self, db: &RoverDb, file: FileId) -> HookResult<Vec<StructureViewElement>> {
        presentation::structure_view(db, file)
    }

    fn todo_items(&self, db: &RoverDb, file: FileId) -> HookResult<Vec<TodoItem>> {
        todo::todo_items(db, file)
    }

    fn highlight_usages(&self, db: &RoverDb, editor: &Editor) -> HookResult<Vec<TextRange>> {
        highlight_usages::highlight_usages(db, editor)
    }

    fn documentation(&self, db: &RoverDb, editor: &Editor) -> HookResult<Option<String>> {
        presentation::documentation(db, editor)
    }

    fn rendered_documentation(&self, db: &RoverDb, editor: &Editor) -> HookResult<Option<String>> {
        presentation::rendered_documentation(db, editor)
    }

    fn documentation_element_for_link(
        &self,
        db: &RoverDb,
        file: FileId,
        offset: TextSize,
        link: &str,
        follow_macro_expansions: bool,
    ) -> HookResult<Option<NodeKey>> {
        presentation::documentation_element_for_link(
            db,
            file,
            offset,
            link,
            follow_macro_expansions,
        )
    }

    fn documentation_link_target_file(
        &self,
        db: &RoverDb,
        file: FileId,
        offset: TextSize,
        context: DocLinkContext,
        link: &str,
        follow_macro_expansions: bool,
    ) -> HookResult<Option<VfsPath>> {
        presentation::documentation_link_target_file(
            db,
            file,
            offset,
            context,
            link,
            follow_macro_expansions,
        )
    }

    fn parameter_info(
        &self,
        db: &RoverDb,
        editor: &Editor,
        handler: ParameterInfoHandlerKind,
    ) -> HookResult<Option<ParameterInfo>> {
        presentation::parameter_info(db, editor, handler)
    }

    fn quick_navigation_info(&self, db: &RoverDb, editor: &Editor) -> HookResult<Option<String>> {
        presentation::quick_navigation_info(db, editor)
    }

    fn implementation_view_text(
        &self,
        db: &RoverDb,
        editor: &Editor,
    ) -> HookResult<Option<String>> {
        presentation::implementation_view_text(db, editor)
    }

    fn goto_implementation_targets(
        &self,
        db: &RoverDb,
        editor: &mut Editor,
    ) -> HookResult<Vec<String>> {
        navigation::goto_implementation_targets(db, editor)
    }

    fn documentation_urls(&self, db: &RoverDb, editor: &Editor) -> HookResult<Vec<String>> {
        presentation::documentation_urls(db, editor)
    }

    fn mir_dump(&self, db: &RoverDb, file: FileId, fn_name: &str) -> HookResult<String> {
        mir_pretty_printer::mir_dump(db, file, fn_name)
    }

    fn mir_dataflow_dump(
        &self,
        db: &RoverDb,
        file: FileId,
        fn_name: &str,
        analysis: MirDataflowAnalysis,
    ) -> HookResult<String> {
        mir_dataflow::mir_dataflow_dump(db, file, fn_name, analysis)
    }

    fn run_configurations(&self, db: &RoverDb, editor: &Editor) -> HookResult<String> {
        presentation::run_configurations(db, editor)
    }

    fn run_configurations_for(
        &self,
        db: &RoverDb,
        context: ProducerContext<'_>,
        template: &serde_json::Value,
    ) -> HookResult<String> {
        run_configurations::run_configurations_for(db, context, template)
    }

    fn run_configuration_from_context(
        &self,
        db: &RoverDb,
        context: RunConfigurationContext<'_>,
        producer: RunConfigurationProducerKind,
    ) -> HookResult<Option<CargoCommandConfiguration>> {
        runconfig::run_configuration_from_context(db, context, producer)
    }

    fn is_configuration_from_context(
        &self,
        db: &RoverDb,
        configuration: &CargoCommandConfiguration,
        context: RunConfigurationContext<'_>,
        producer: RunConfigurationProducerKind,
    ) -> HookResult<bool> {
        runconfig::is_configuration_from_context(db, configuration, context, producer)
    }

    fn execute_run_configuration(
        &self,
        db: &RoverDb,
        configuration: &CargoCommandConfiguration,
    ) -> HookResult<ExecutionOutcome> {
        runconfig::execute_run_configuration(db, configuration)
    }

    fn build(
        &self,
        db: &RoverDb,
        configuration: &CargoCommandConfiguration,
        indicator: Arc<dyn BuildProgress>,
        listener: &mut dyn FnMut(BuildViewEvent),
    ) -> HookResult<CargoBuildResult> {
        runconfig::build(db, configuration, indicator, listener)
    }

    fn perform_build_action(
        &self,
        db: &RoverDb,
        selected_configuration: Option<&CargoCommandConfiguration>,
        indicator: Arc<dyn BuildProgress>,
        listener: &mut dyn FnMut(BuildViewEvent),
    ) -> HookResult<Option<CargoCommandLine>> {
        runconfig::perform_build_action(db, selected_configuration, indicator, listener)
    }

    fn test_location(&self, db: &RoverDb, url: &str) -> HookResult<Option<(FileId, TextSize)>> {
        runconfig::test_location(db, url)
    }

    fn testmark(&self, name: &str) -> Option<&'static Testmark> {
        project::testmark(name)
    }
}
