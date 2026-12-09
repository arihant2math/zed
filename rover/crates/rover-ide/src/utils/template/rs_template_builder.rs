//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/utils/template/RsTemplateBuilder.kt

use rover_base::text::TextRange;
use rover_core::psi::element::PsiElement;
use rover_core::psi::rs_file::RsFileBase;
use rover_db::RoverDb;
use rover_db::edit::Document;
use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;

use crate::framework::editor::{
    Editor, InlineTemplate, RangeMarkerId, TemplateExpression, TemplateListener, TemplateResult,
};
use crate::intentions::util::macros::RsIntentionInsideMacroExpansionContext;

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
        todo!()
    }

    pub fn replace_element(
        &mut self,
        db: &RoverDb,
        element: &impl PsiElement,
        replacement_text: Option<&str>,
    ) -> &mut Self {
        todo!()
    }

    pub fn replace_element_with_range_within_element(
        &mut self,
        db: &RoverDb,
        element: &impl PsiElement,
        range_within_element: TextRange,
        replacement_text: Option<&str>,
    ) -> &mut Self {
        todo!()
    }

    pub fn replace_element_expression(
        &mut self,
        db: &RoverDb,
        element: &impl PsiElement,
        expression: TemplateExpression,
    ) -> &mut Self {
        todo!()
    }

    pub fn replace_element_with_range_within_element_expression(
        &mut self,
        db: &RoverDb,
        element: &impl PsiElement,
        range_within_element: TextRange,
        expression: TemplateExpression,
    ) -> &mut Self {
        todo!()
    }

    fn replace_element_with_variable(
        &mut self,
        db: &RoverDb,
        element: &impl PsiElement,
        variable: &TemplateVariable,
        replacement_text: Option<&str>,
    ) -> &mut Self {
        todo!()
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
        debug_assert!(previous.is_none(), "the variable `{name}` is already defined");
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
        todo!()
    }

    /// Replaces the collected elements with an inline template and starts it in the host
    /// editor. Returns the highlighting of the usages of the template variables if
    /// [`Self::with_expressions_highlighting`] was requested and the template is still running;
    /// the caller updates it on stop changes.
    pub fn run_inline(&mut self, db: &RoverDb) -> Option<RsTemplateHighlighting> {
        todo!()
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
        &self,
        editor: &Editor,
        template: &InlineTemplate,
    ) -> Option<RsTemplateHighlighting> {
        todo!()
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
        todo!()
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
    highlighters: Vec<TextRange>,
}

impl RsTemplateHighlighting {
    /// `var_to_usages` maps a variable to the indices of the template segments mirroring it.
    pub fn new(var_to_usages: FxHashMap<SmolStr, FxHashSet<usize>>) -> RsTemplateHighlighting {
        RsTemplateHighlighting {
            var_to_usages,
            highlighters: Vec::new(),
        }
    }

    pub fn highlighters(&self) -> &[TextRange] {
        &self.highlighters
    }

    pub fn highlight_variables_at(&mut self, host_editor: &Editor, variable: &str) {
        todo!()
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
