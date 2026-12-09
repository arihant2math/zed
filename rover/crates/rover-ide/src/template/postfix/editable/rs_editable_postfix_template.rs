//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/template/postfix/editable/RsEditablePostfixTemplate.kt

use std::sync::Arc;

use rover_base::text::TextSize;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_db::RoverDb;
use rover_db::edit::Document;
use rover_syntax::generated::nodes::{RsExpr, RsExprStmt};
use rover_syntax::generated::SyntaxKind;
use rustc_hash::FxHashSet;
use smol_str::SmolStr;

use crate::framework::TemplateExpression;
use crate::template::postfix::{
    PostfixTemplateExpressionSelectorBase, PostfixTemplateProvider, RsExprParentsSelector,
};
use crate::template::postfix::editable::rs_postfix_template_expression_condition::{
    PostfixTemplateExpressionCondition, RsPostfixTemplateExpressionCondition,
};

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
        self.segments.clear();
        let text = self.string_template.as_bytes();
        let is_name_byte = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_';
        let mut i = 0;
        while i < text.len() {
            if text[i] != b'$' {
                i += 1;
            } else if text.get(i + 1) == Some(&b'$') {
                i += 2;
            } else {
                let name_len = text[i + 1..]
                    .iter()
                    .take_while(|&&byte| is_name_byte(byte))
                    .count();
                let end = i + 1 + name_len;
                if name_len > 0 && text.get(end) == Some(&b'$') {
                    self.segments
                        .push(SmolStr::new(&self.string_template[i + 1..end]));
                    i = end + 1;
                } else {
                    i += 1;
                }
            }
        }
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
        if db.is_dumb_mode() {
            return Vec::new();
        }

        let all_expressions = PostfixTemplateExpressionSelectorBase::get_expressions(
            &RsExprParentsSelector::default(),
            db,
            context,
            document,
            offset,
        );
        let expressions = if self.use_topmost_expression {
            let mut topmost: Option<PsiNode<RsNode>> = None;
            for expr in all_expressions {
                if topmost
                    .as_ref()
                    .is_none_or(|it| it.text_range().len() < expr.text_range().len())
                {
                    topmost = Some(expr);
                }
            }
            match topmost {
                Some(expr) => vec![expr],
                None => return Vec::new(),
            }
        } else {
            all_expressions
        };

        // accept expression of any type if list is empty (it's default state)
        if self.expression_types.is_empty() && context.cast::<RsExpr>().is_some() {
            return expressions;
        }

        expressions
            .into_iter()
            .filter(|e| {
                psi_error_filter(db, e)
                    && e.cast::<RsExpr>().is_some()
                    && e.text_range().end() == offset
                    && self.expression_composite_condition(db, e)
            })
            .collect()
    }

    pub fn get_topmost_expression(
        &self,
        db: &RoverDb,
        element: &PsiNode<RsNode>,
    ) -> PsiNode<RsNode> {
        match element.parent(db) {
            Some(parent) if parent.cast::<RsExprStmt>().is_some() => parent,
            _ => element.clone(),
        }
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
        let Some(expr) = element.cast::<RsExpr>() else {
            return false;
        };
        self.expression_types
            .iter()
            .any(|condition| condition.value(db, &expr))
            || self.expression_types.is_empty()
    }

    pub fn create_template(template_text: &str) -> TemplateImpl {
        let mut template = TemplateImpl::new("fakeKey", template_text, "");
        template.set_to_reformat(false);
        template.parse_segments();

        // turn segments (words surrounded by '$' char) into variables
        for i in 0..template.segments_count() {
            let segment_name = SmolStr::new(template.segment_name(i));
            let internal_name = segment_name == "EXPR"
                || segment_name == TemplateImpl::ARG
                || TemplateImpl::INTERNAL_VARS.contains(&segment_name.as_str());
            if !internal_name {
                template.add_variable(
                    &segment_name,
                    TemplateExpression::Constant(segment_name.to_string()),
                    true,
                );
            }
        }

        template
    }
}

fn psi_error_filter(db: &RoverDb, element: &PsiNode<RsNode>) -> bool {
    !element
        .syntax(db)
        .descendants()
        .any(|node| node.kind() == SyntaxKind::ERROR.raw())
}
