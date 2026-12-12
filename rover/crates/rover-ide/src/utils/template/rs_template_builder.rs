//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/utils/template/RsTemplateBuilder.kt

use rover_base::text::{TextRange, TextSize};
use rover_core::injected::InjectedFile;
use rover_core::psi::element::PsiElement;
use rover_core::psi::rs_file::RsFileBase;
use rover_db::RoverDb;
use rover_db::edit::Document;
use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;

use crate::framework::editor::{
    Editor, InlineTemplate, RangeMarkerId, TemplateExpression, TemplateFinishAction,
    TemplateListener, TemplateResult, TemplateSegment,
};
use crate::intentions::util::macros::{
    IntentionInMacroUtil, RsIntentionInsideMacroExpansionContext,
};

/// A wrapper for the inline templates of [`Editor`], IntelliJ's `TemplateBuilder`.
pub struct RsTemplateBuilder<'a> {
    host_psi_file: RsFileBase,
    editor: &'a mut Editor,
    macro_expansion_context: Option<&'a mut RsIntentionInsideMacroExpansionContext>,
    elements_to_replace: Vec<RsTemplateElement>,
    /// The variables introduced so far with the number of segments mirroring each of them.
    variables: FxHashMap<SmolStr, u32>,
    usage_to_var: FxHashMap<SmolStr, SmolStr>,
    variable_counter: u32,
    highlight_expressions: bool,
    disable_daemon_highlighting: bool,
    listeners: Vec<TemplateListener>,
    finish_actions: Vec<TemplateFinishAction>,
}

struct RsTemplateElement {
    range: RangeMarkerId,
    expression: Option<TemplateExpression>,
    variable_name: Option<SmolStr>,
    always_stop_at: bool,
}

struct RsUnwrappedTemplateElement {
    range: TextRange,
    expression: Option<TemplateExpression>,
    variable_name: Option<SmolStr>,
    always_stop_at: bool,
}

impl<'a> RsTemplateBuilder<'a> {
    pub fn new(host_psi_file: RsFileBase, editor: &'a mut Editor) -> RsTemplateBuilder<'a> {
        RsTemplateBuilder {
            host_psi_file,
            editor,
            macro_expansion_context: None,
            elements_to_replace: Vec::new(),
            variables: FxHashMap::default(),
            usage_to_var: FxHashMap::default(),
            variable_counter: 0,
            highlight_expressions: false,
            disable_daemon_highlighting: false,
            listeners: Vec::new(),
            finish_actions: Vec::new(),
        }
    }

    /// Sets the context of the intention running on the macro expansion copy `editor` is the
    /// editor of, needed to map the elements of the copy to the macro call body.
    pub fn with_macro_expansion_context(
        &mut self,
        context: &'a mut RsIntentionInsideMacroExpansionContext,
    ) -> &mut Self {
        self.macro_expansion_context = Some(context);
        self
    }

    fn host_document(&mut self) -> &Document {
        self.editor.unwrap_editor().document()
    }

    fn replace_range_marker(
        &mut self,
        range: Option<RangeMarkerId>,
        expression: Option<TemplateExpression>,
        variable_name: Option<SmolStr>,
        always_stop_at: bool,
    ) {
        if let Some(range) = range {
            self.elements_to_replace.push(RsTemplateElement {
                range,
                expression,
                variable_name,
                always_stop_at,
            });
        }
    }

    /// The marker of `range_within_element` (the whole element by default) in the host editor,
    /// `None` if the range cannot be mapped to it.
    fn psi_to_range_marker(
        &mut self,
        db: &RoverDb,
        element: &impl PsiElement,
        range_within_element: Option<TextRange>,
    ) -> Option<RangeMarkerId> {
        let range_within_element = range_within_element
            .unwrap_or_else(|| TextRange::new(TextSize::ZERO, element.text_range().len()));
        let absolute_range = range_within_element.shift_right(element.text_range().start());
        let is_in_expansion_copy = self.editor.macro_expansion_context().is_some()
            && element.psi().file_id() == Some(self.editor.file_id());
        let range = if is_in_expansion_copy {
            let context = self.macro_expansion_context.as_deref()?;
            let body_offset = context.root_macro_call_body_offset(self.editor.unwrap_editor())?;
            let mapped = context
                .range_map
                .map_text_range_from_expansion_to_call_body(absolute_range);
            let [mapped] = mapped.as_slice() else {
                return None;
            };
            mapped.src_range().shift_right(body_offset)
        } else if element.psi().file_id().is_none()
            && let Some(injected) = InjectedFile::of_root(&element.syntax(db).root())
        {
            injected.injected_to_host(absolute_range)?
        } else {
            absolute_range
        };
        if range.end() > self.host_document().len() {
            return None;
        }
        Some(self.editor.unwrap_editor().create_range_marker(range))
    }

    pub fn replace_element(
        &mut self,
        db: &RoverDb,
        element: &impl PsiElement,
        replacement_text: Option<&str>,
    ) -> &mut Self {
        let range = self.psi_to_range_marker(db, element, None);
        self.replace_range_marker(range, constant(replacement_text), None, true);
        self
    }

    pub fn replace_element_with_range_within_element(
        &mut self,
        db: &RoverDb,
        element: &impl PsiElement,
        range_within_element: TextRange,
        replacement_text: Option<&str>,
    ) -> &mut Self {
        let range = self.psi_to_range_marker(db, element, Some(range_within_element));
        self.replace_range_marker(range, constant(replacement_text), None, true);
        self
    }

    pub fn replace_element_expression(
        &mut self,
        db: &RoverDb,
        element: &impl PsiElement,
        expression: TemplateExpression,
    ) -> &mut Self {
        let range = self.psi_to_range_marker(db, element, None);
        self.replace_range_marker(range, Some(expression), None, true);
        self
    }

    pub fn replace_element_with_range_within_element_expression(
        &mut self,
        db: &RoverDb,
        element: &impl PsiElement,
        range_within_element: TextRange,
        expression: TemplateExpression,
    ) -> &mut Self {
        let range = self.psi_to_range_marker(db, element, Some(range_within_element));
        self.replace_range_marker(range, Some(expression), None, true);
        self
    }

    fn replace_element_with_variable(
        &mut self,
        db: &RoverDb,
        element: &impl PsiElement,
        variable: &TemplateVariable,
        replacement_text: Option<&str>,
    ) -> &mut Self {
        let range = self.psi_to_range_marker(db, element, None);
        self.replace_range_marker(
            range,
            constant(replacement_text),
            Some(variable.name.clone()),
            true,
        );
        self
    }

    pub fn introduce_variable(
        &mut self,
        db: &RoverDb,
        element: &impl PsiElement,
        replacement_text: Option<&str>,
    ) -> TemplateVariable {
        let variable = self.new_variable();
        self.replace_element_with_variable(db, element, &variable, replacement_text);
        variable
    }

    fn new_variable(&mut self) -> TemplateVariable {
        let name = loop {
            self.variable_counter += 1;
            let name = SmolStr::from(format!("variable{}", self.variable_counter));
            if !self.variables.contains_key(&name) {
                break name;
            }
        };
        self.new_variable_with_name(name)
    }

    fn new_variable_with_name(&mut self, name: SmolStr) -> TemplateVariable {
        let previous = self.variables.insert(name.clone(), 0);
        debug_assert!(
            previous.is_none(),
            "the variable `{name}` is already defined"
        );
        TemplateVariable { name }
    }

    pub fn with_expressions_highlighting(&mut self) -> &mut Self {
        self.highlight_expressions = true;
        self
    }

    pub fn with_disabled_daemon_highlighting(&mut self) -> &mut Self {
        self.disable_daemon_highlighting = true;
        self
    }

    pub fn with_listener(&mut self, listener: TemplateListener) -> &mut Self {
        self.listeners.push(listener);
        self
    }

    pub fn with_result_listener(
        &mut self,
        listener: impl FnOnce(TemplateResult) + Send + 'static,
    ) -> &mut Self {
        self.with_listener(Box::new(listener))
    }

    /// Runs `action` once the user finishes the template, with the document committed.
    pub fn with_finish_action(
        &mut self,
        action: impl FnOnce(&RoverDb, &mut Editor) + Send + 'static,
    ) -> &mut Self {
        self.finish_actions.push(Box::new(action));
        self
    }

    fn with_finish_result_listener(
        &mut self,
        on_finish: impl FnOnce() + Send + 'static,
    ) -> &mut Self {
        self.with_result_listener(|result| {
            if result == TemplateResult::Finished {
                on_finish();
            }
        })
    }

    fn do_postponed_operations_and_commit(db: &RoverDb, editor: &mut Editor) {
        if let Err(err) = editor.commit(db) {
            tracing::warn!("failed to commit the document of the template editor: {err}");
        }
    }

    /// Replaces the collected elements with an inline template and starts it in the host
    /// editor. Returns the highlighting of the usages of the template variables if
    /// [`Self::with_expressions_highlighting`] was requested and the template is still running;
    /// the caller updates it on stop changes.
    pub fn run_inline(&mut self, db: &RoverDb) -> Option<RsTemplateHighlighting> {
        let is_expansion_copy = self.editor.macro_expansion_context().is_some();
        if is_expansion_copy {
            if self
                .macro_expansion_context
                .as_deref()
                .is_some_and(|context| context.broken)
            {
                return None;
            }
            IntentionInMacroUtil::finish_action_in_macro_expansion_copy_editor(db, self.editor);
        }

        Self::do_postponed_operations_and_commit(db, self.editor);
        if is_expansion_copy {
            Self::do_postponed_operations_and_commit(db, self.editor.unwrap_editor());
        }

        if self.elements_to_replace.is_empty() {
            return None;
        }

        let host = self.editor.unwrap_editor();
        let mut common_range: Option<TextRange> = None;
        let mut elements = Vec::with_capacity(self.elements_to_replace.len());
        for element in std::mem::take(&mut self.elements_to_replace) {
            let range = host.marker_range(element.range);
            host.dispose_range_marker(element.range);
            let Some(range) = range else {
                continue;
            };
            common_range = Some(common_range.map_or(range, |common| common.cover(range)));
            elements.push(RsUnwrappedTemplateElement {
                range,
                expression: element.expression,
                variable_name: element.variable_name,
                always_stop_at: element.always_stop_at,
            });
        }
        let common_range = common_range?;
        elements.sort_by_key(|element| element.range.start());

        let host_file = RsFileBase::from_file_id(db, host.file_id())
            .unwrap_or_else(|| self.host_psi_file.clone());
        let owner_range = host_file
            .syntax(db)
            .token_at_offset(common_range.start())
            .right_biased()
            .and_then(|token| {
                std::iter::once(token.text_range())
                    .chain(
                        token
                            .parent()
                            .into_iter()
                            .flat_map(|parent| parent.ancestors())
                            .map(|node| node.text_range()),
                    )
                    .find(|range| range.contains_range(common_range))
            })?;

        let segments = elements
            .into_iter()
            .enumerate()
            .map(|(index, element)| {
                let expression = element.expression.unwrap_or_else(|| {
                    TemplateExpression::Constant(host.text()[element.range].to_owned())
                });
                TemplateSegment {
                    range: element.range,
                    variable: element
                        .variable_name
                        .unwrap_or_else(|| SmolStr::from(format!("__Variable{index}"))),
                    expression,
                    always_stop_at: element.always_stop_at,
                }
            })
            .collect();
        let template = InlineTemplate {
            range: owner_range,
            segments,
        };

        host.move_caret_to_offset(owner_range.start());
        let listeners = std::mem::take(&mut self.listeners);
        let finish_actions = std::mem::take(&mut self.finish_actions);
        if let Err(err) = host.run_inline_template_with_finish_actions(
            template.clone(),
            listeners,
            finish_actions,
        ) {
            tracing::warn!("failed to run the inline template: {err}");
            return None;
        }

        if host.template_state().is_none() || !self.highlight_expressions {
            return None;
        }
        Self::setup_usage_highlighting(&self.variables, &self.usage_to_var, host, &template)
    }

    pub fn run_inline_with_on_finish(
        &mut self,
        db: &RoverDb,
        on_finish: impl FnOnce() + Send + 'static,
    ) -> Option<RsTemplateHighlighting> {
        self.with_finish_result_listener(on_finish);
        self.run_inline(db)
    }

    fn setup_usage_highlighting(
        variables: &FxHashMap<SmolStr, u32>,
        usage_to_var: &FxHashMap<SmolStr, SmolStr>,
        editor: &Editor,
        template: &InlineTemplate,
    ) -> Option<RsTemplateHighlighting> {
        let mut var_to_usages: FxHashMap<SmolStr, FxHashSet<usize>> = FxHashMap::default();
        for (index, segment) in template.segments.iter().enumerate() {
            if variables.contains_key(&segment.variable) {
                continue;
            }
            if let Some(parent) = usage_to_var.get(&segment.variable) {
                var_to_usages
                    .entry(parent.clone())
                    .or_default()
                    .insert(index);
            }
        }
        if var_to_usages.is_empty() {
            return None;
        }

        let mut highlighting = RsTemplateHighlighting::new(var_to_usages);
        highlighting.usage_positions = highlighting
            .var_to_usages
            .iter()
            .map(|(variable, usages)| {
                let linked = template
                    .segments
                    .iter()
                    .enumerate()
                    .filter(|(_, segment)| is_linked_to(segment, variable))
                    .map(|(index, _)| index);
                let positions = linked
                    .enumerate()
                    .filter(|(_, index)| usages.contains(index))
                    .map(|(position, _)| position)
                    .collect();
                (variable.clone(), positions)
            })
            .collect();
        let current = editor.template_state()?.current_variable().clone();
        highlighting.highlight_variables_at(editor, &current);
        Some(highlighting)
    }
}

/// A variable of an [`RsTemplateBuilder`]: its first occurrence is edited by the user, other
/// occurrences ([`Self::replace_element_with_variable`]) follow it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TemplateVariable {
    pub name: SmolStr,
}

impl TemplateVariable {
    pub fn replace_element_with_variable(
        &self,
        db: &RoverDb,
        builder: &mut RsTemplateBuilder<'_>,
        element: &impl PsiElement,
    ) {
        let range = builder.psi_to_range_marker(db, element, None);
        let variable_name = self.new_subsequent_variable(builder);
        builder.replace_range_marker(
            range,
            Some(TemplateExpression::Variable(self.name.clone())),
            Some(variable_name),
            false,
        );
    }

    fn new_subsequent_variable(&self, builder: &mut RsTemplateBuilder<'_>) -> SmolStr {
        let counter = builder.variables.entry(self.name.clone()).or_insert(0);
        let dependent_var = SmolStr::from(format!("{}_{}", self.name, counter));
        *counter += 1;
        builder
            .usage_to_var
            .insert(dependent_var.clone(), self.name.clone());
        dependent_var
    }
}

/// Highlights the usages of the template variable being edited, IntelliJ's
/// `RsTemplateHighlighting`. The highlighted ranges are in the host editor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RsTemplateHighlighting {
    var_to_usages: FxHashMap<SmolStr, FxHashSet<usize>>,
    /// For each variable, the positions of its usages among the linked ranges of the template
    /// while the variable is being edited, see [`Editor::template_linked_ranges`].
    usage_positions: FxHashMap<SmolStr, Vec<usize>>,
    highlighters: Vec<TextRange>,
}

/// Whether `segment` is edited together with `variable`: it is the variable itself or mirrors it.
fn is_linked_to(segment: &TemplateSegment, variable: &str) -> bool {
    segment.variable == variable
        || matches!(
            &segment.expression,
            TemplateExpression::Variable(name) if name == variable
        )
}

fn constant(text: Option<&str>) -> Option<TemplateExpression> {
    text.map(|text| TemplateExpression::Constant(text.to_owned()))
}

impl RsTemplateHighlighting {
    /// `var_to_usages` maps a variable to the indices of the template segments mirroring it.
    pub fn new(var_to_usages: FxHashMap<SmolStr, FxHashSet<usize>>) -> RsTemplateHighlighting {
        RsTemplateHighlighting {
            var_to_usages,
            usage_positions: FxHashMap::default(),
            highlighters: Vec::new(),
        }
    }

    pub fn highlighters(&self) -> &[TextRange] {
        &self.highlighters
    }

    pub fn highlight_variables_at(&mut self, host_editor: &Editor, variable: &str) {
        self.release_highlighters();
        let Some(positions) = self.usage_positions.get(variable) else {
            return;
        };
        let is_current = host_editor
            .template_state()
            .is_some_and(|state| state.current_variable() == variable);
        if !is_current {
            return;
        }
        let linked = host_editor.template_linked_ranges();
        self.highlighters = positions
            .iter()
            .filter_map(|&position| linked.get(position).copied())
            .collect();
    }

    /// Called when the template moves to another stop; `new_variable` is `None` if the template
    /// has no current variable anymore.
    pub fn current_variable_changed(&mut self, host_editor: &Editor, new_variable: Option<&str>) {
        if let Some(variable) = new_variable {
            self.highlight_variables_at(host_editor, variable);
        }
    }

    pub fn dispose(&mut self) {
        self.release_highlighters();
    }

    fn release_highlighters(&mut self) {
        self.highlighters.clear();
    }
}
