//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/template/postfix/editable/RsEditablePostfixTemplate.kt

use std::sync::Arc;

use rover_base::text::TextSize;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_db::RoverDb;
use rover_db::edit::Document;
use rustc_hash::FxHashSet;
use smol_str::SmolStr;

use crate::framework::TemplateExpression;
use crate::template::postfix::PostfixTemplateProvider;
use crate::template::postfix::editable::rs_postfix_template_expression_condition::RsPostfixTemplateExpressionCondition;

/// A variable of a [`TemplateImpl`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateVariable {
    pub name: SmolStr,
    pub default_value: TemplateExpression,
    pub always_stop_at: bool,
}

/// A live template: text with `$VARIABLE$` segments, IntelliJ's `TemplateImpl`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateImpl {
    key: SmolStr,
    string_template: String,
    group: SmolStr,
    is_to_reformat: bool,
    segments: Vec<SmolStr>,
    variables: Vec<TemplateVariable>,
}

impl TemplateImpl {
    pub const ARG: &'static str = "ARG";
    pub const END: &'static str = "END";
    pub const SELECTION: &'static str = "SELECTION";
    pub const SELECTION_START: &'static str = "SELECTION_START";
    pub const SELECTION_END: &'static str = "SELECTION_END";
    pub const INTERNAL_VARS: [&'static str; 4] = [
        TemplateImpl::END,
        TemplateImpl::SELECTION,
        TemplateImpl::SELECTION_START,
        TemplateImpl::SELECTION_END,
    ];

    pub fn new(key: &str, string_template: &str, group: &str) -> TemplateImpl {
        TemplateImpl {
            key: key.into(),
            string_template: string_template.to_owned(),
            group: group.into(),
            is_to_reformat: true,
            segments: Vec::new(),
            variables: Vec::new(),
        }
    }

    pub fn key(&self) -> &str {
        &self.key
    }

    pub fn string_template(&self) -> &str {
        &self.string_template
    }

    pub fn group_name(&self) -> &str {
        &self.group
    }

    pub fn is_to_reformat(&self) -> bool {
        self.is_to_reformat
    }

    pub fn set_to_reformat(&mut self, is_to_reformat: bool) {
        self.is_to_reformat = is_to_reformat;
    }

    pub fn variables(&self) -> &[TemplateVariable] {
        &self.variables
    }

    /// Splits the template text into segments: words surrounded by `$`.
    pub fn parse_segments(&mut self) {
        todo!()
    }

    pub fn segments_count(&self) -> usize {
        self.segments.len()
    }

    pub fn segment_name(&self, index: usize) -> &str {
        &self.segments[index]
    }

    pub fn add_variable(
        &mut self,
        name: &str,
        default_value: TemplateExpression,
        always_stop_at: bool,
    ) {
        self.variables.push(TemplateVariable {
            name: name.into(),
            default_value,
            always_stop_at,
        });
    }
}

/// A user-defined postfix template backed by a live template, applicable to expressions
/// satisfying one of its conditions.
#[derive(Clone)]
pub struct RsEditablePostfixTemplate {
    template_id: String,
    template_name: String,
    live_template: TemplateImpl,
    example: String,
    expression_types: FxHashSet<RsPostfixTemplateExpressionCondition>,
    use_topmost_expression: bool,
    provider: Arc<dyn PostfixTemplateProvider>,
}

impl RsEditablePostfixTemplate {
    pub fn new(
        template_id: &str,
        template_name: &str,
        template_text: &str,
        example: &str,
        expression_types: FxHashSet<RsPostfixTemplateExpressionCondition>,
        use_topmost_expression: bool,
        provider: Arc<dyn PostfixTemplateProvider>,
    ) -> RsEditablePostfixTemplate {
        RsEditablePostfixTemplate {
            template_id: template_id.to_owned(),
            template_name: template_name.to_owned(),
            live_template: RsEditablePostfixTemplate::create_template(template_text),
            example: example.to_owned(),
            expression_types,
            use_topmost_expression,
            provider,
        }
    }

    pub fn id(&self) -> &str {
        &self.template_id
    }

    pub fn name(&self) -> &str {
        &self.template_name
    }

    pub fn example(&self) -> &str {
        &self.example
    }

    pub fn live_template(&self) -> &TemplateImpl {
        &self.live_template
    }

    pub fn provider(&self) -> &Arc<dyn PostfixTemplateProvider> {
        &self.provider
    }

    pub fn expression_conditions(&self) -> &FxHashSet<RsPostfixTemplateExpressionCondition> {
        &self.expression_types
    }

    pub fn is_use_topmost_expression(&self) -> bool {
        self.use_topmost_expression
    }

    pub fn is_builtin(&self) -> bool {
        false
    }

    pub fn get_expressions(
        &self,
        db: &RoverDb,
        context: &PsiNode<RsNode>,
        document: &Document,
        offset: TextSize,
    ) -> Vec<PsiNode<RsNode>> {
        todo!()
    }

    pub fn get_topmost_expression(
        &self,
        db: &RoverDb,
        element: &PsiNode<RsNode>,
    ) -> PsiNode<RsNode> {
        todo!()
    }

    /// The element removed when the template is expanded.
    pub fn get_element_to_remove(
        &self,
        db: &RoverDb,
        element: &PsiNode<RsNode>,
    ) -> PsiNode<RsNode> {
        if self.use_topmost_expression {
            self.get_topmost_expression(db, element)
        } else {
            element.clone()
        }
    }

    /// Whether the expression satisfies any of the conditions, or there are no conditions.
    pub fn expression_composite_condition(&self, db: &RoverDb, element: &PsiNode<RsNode>) -> bool {
        todo!()
    }

    pub fn create_template(template_text: &str) -> TemplateImpl {
        todo!()
    }
}

fn psi_error_filter(db: &RoverDb, element: &PsiNode<RsNode>) -> bool {
    todo!()
}
