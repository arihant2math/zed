//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/template/postfix/RsPostfixTemplateProvider.kt

use std::any::Any;
use std::sync::Arc;

use rover_base::bundle::RsBundle;
use rover_base::constants::RsLanguage;
use rover_base::text::TextSize;
use rover_core::psi::element::{PsiElement, PsiNode, RsNode};
use rover_core::psi::rs_file::RsFileBase;
use rover_db::RoverDb;
use rover_db::edit::{Document, PsiTransaction};
use rover_syntax::generated::nodes::RsExpr;
use rustc_hash::FxHashSet;

use crate::framework::editor::ErrorHint;
use crate::framework::refactoring::{
    RefactoringConflict, RefactoringContext, RefactoringPrepareData, RefactoringUi,
    RefactoringUserInput,
};
use crate::framework::{ActionContext, Editor};
use crate::refactoring::introduce_variable::extract_expression;
use crate::template::postfix::editable::{
    PostfixTemplateExpressionCondition, RsEditablePostfixTemplate,
    RsPostfixTemplateExpressionCondition, SettingsElement, TemplateImpl,
};
use crate::template::postfix::{
    AssertPostfixTemplate, DbgPostfixTemplate, DbgrPostfixTemplate, DebugAssertPostfixTemplate,
    DerefPostfixTemplate, ElseExpressionPostfixTemplate, ErrPostfixTemplate,
    IfExpressionPostfixTemplate, IterPostfixTemplate, LambdaPostfixTemplate, MatchPostfixTemplate,
    NotPostfixTemplate, OkPostfixTemplate, ParenPostfixTemplate, PostfixTemplateExpressionSelector,
    PrintlnPostfixTemplate, RefExprPostfixTemplate, RefTypePostfixTemplate,
    RefmExprPostfixTemplate, RefmTypePostfixTemplate, RsExprParentsSelector, SlicePostfixTemplate,
    SomePostfixTemplate, StringBasedPostfixTemplate, WhileExpressionPostfixTemplate,
    WhileNotExpressionPostfixTemplate, WrapTypePathPostfixTemplate,
};

const CANT_EXPAND_MESSAGE: &str = "Can't expand postfix template";
const TOPMOST_ATTR: &str = "topmost";
const TEMPLATE_VALUE_ATTR: &str = "template.value";
const CONDITION_ATTRS: [&str; 2] =
    [
        <RsPostfixTemplateExpressionCondition as PostfixTemplateExpressionCondition<
            PsiNode<RsExpr>,
        >>::ID_ATTR,
        RsPostfixTemplateExpressionCondition::USER_ENTERED_TYPE_NAME_ATTRIBUTE,
    ];

/// A template expanded by typing `.key` after an element, IntelliJ's `PostfixTemplate`.
pub trait PostfixTemplate: Send + Sync {
    fn id(&self) -> String {
        format!("{}#{}", std::any::type_name::<Self>(), self.key())
    }

    fn presentable_name(&self) -> &str;

    fn key(&self) -> String {
        format!(".{}", self.presentable_name())
    }

    fn example(&self) -> &str;

    fn start_in_write_action(&self) -> bool {
        true
    }

    fn is_builtin(&self) -> bool {
        true
    }

    fn is_editable(&self) -> bool {
        true
    }

    fn is_applicable(
        &self,
        db: &RoverDb,
        context: &PsiNode<RsNode>,
        copy_document: &Document,
        new_offset: TextSize,
    ) -> bool;

    fn expand(&self, ctx: &mut ActionContext<'_>, context: &PsiNode<RsNode>);

    fn as_any(&self) -> &dyn Any;
}

/// A postfix template applied to one of the elements found by its selector, IntelliJ's
/// `PostfixTemplateWithExpressionSelector`.
pub trait PostfixTemplateWithExpressionSelector: Send + Sync + 'static {
    fn presentable_name(&self) -> &str;

    fn example(&self) -> &str;

    fn selector(&self) -> &dyn PostfixTemplateExpressionSelector;

    fn expand_for_choose_expression(
        &self,
        ctx: &mut ActionContext<'_>,
        expression: &PsiNode<RsNode>,
    );

    fn prepare_and_expand_for_choose_expression(
        &self,
        ctx: &mut ActionContext<'_>,
        expression: &PsiNode<RsNode>,
    ) {
        self.expand_for_choose_expression(ctx, expression);
    }
}

impl<T: PostfixTemplateWithExpressionSelector> PostfixTemplate for T {
    fn presentable_name(&self) -> &str {
        PostfixTemplateWithExpressionSelector::presentable_name(self)
    }

    fn example(&self) -> &str {
        PostfixTemplateWithExpressionSelector::example(self)
    }

    fn start_in_write_action(&self) -> bool {
        false
    }

    fn is_applicable(
        &self,
        db: &RoverDb,
        context: &PsiNode<RsNode>,
        copy_document: &Document,
        new_offset: TextSize,
    ) -> bool {
        self.selector()
            .has_expression(db, context, copy_document, new_offset)
    }

    /// Expands the template for the expression at the caret; if there are several candidates,
    /// the first one is taken.
    fn expand(&self, ctx: &mut ActionContext<'_>, context: &PsiNode<RsNode>) {
        let db = ctx.db;
        let Some(editor) = ctx.editor() else {
            return;
        };
        let offset = editor.caret_offset();
        let expressions = self
            .selector()
            .get_expressions(db, context, editor.document(), offset);
        let Some(expression) = expressions.first() else {
            editor.add_error_hint(ErrorHint {
                text: CANT_EXPAND_MESSAGE.to_owned(),
                position: None,
            });
            return;
        };
        self.prepare_and_expand_for_choose_expression(ctx, expression);
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// Provides the postfix templates of a language, IntelliJ's `PostfixTemplateProvider`.
pub trait PostfixTemplateProvider: Send + Sync {
    fn id(&self) -> String {
        std::any::type_name::<Self>().to_owned()
    }

    fn presentable_name(&self) -> String;

    fn templates(&self) -> &[Arc<dyn PostfixTemplate>];

    fn is_terminal_symbol(&self, current_char: char) -> bool;

    fn pre_expand(&self, db: &RoverDb, file: &RsFileBase, editor: &mut Editor);

    fn after_expand(&self, db: &RoverDb, file: &RsFileBase, editor: &mut Editor);

    fn pre_check(
        &self,
        db: &RoverDb,
        copy_file: RsFileBase,
        real_editor: &Editor,
        current_offset: TextSize,
    ) -> RsFileBase;

    fn read_external_template(
        self: Arc<Self>,
        _id: &str,
        _name: &str,
        _template: &SettingsElement,
    ) -> Option<Arc<dyn PostfixTemplate>> {
        None
    }

    fn write_external_template(
        &self,
        _template: &dyn PostfixTemplate,
        _parent_element: &mut SettingsElement,
    ) {
    }
}

pub struct RsPostfixTemplateProvider {
    templates: Vec<Arc<dyn PostfixTemplate>>,
}

impl RsPostfixTemplateProvider {
    pub fn new() -> RsPostfixTemplateProvider {
        let templates: Vec<Arc<dyn PostfixTemplate>> = vec![
            Arc::new(AssertPostfixTemplate::new()),
            Arc::new(DebugAssertPostfixTemplate::new()),
            Arc::new(IfExpressionPostfixTemplate::new()),
            Arc::new(ElseExpressionPostfixTemplate::new()),
            Arc::new(WhileExpressionPostfixTemplate::new()),
            Arc::new(WhileNotExpressionPostfixTemplate::new()),
            Arc::new(MatchPostfixTemplate::new()),
            Arc::new(ParenPostfixTemplate::new()),
            Arc::new(LambdaPostfixTemplate::new()),
            Arc::new(NotPostfixTemplate::new()),
            Arc::new(RefExprPostfixTemplate::new()),
            Arc::new(RefmExprPostfixTemplate::new()),
            Arc::new(RefTypePostfixTemplate::new()),
            Arc::new(RefmTypePostfixTemplate::new()),
            Arc::new(DerefPostfixTemplate::new()),
            Arc::new(LetPostfixTemplate::new()),
            Arc::new(IterPostfixTemplate::new("iter")),
            Arc::new(IterPostfixTemplate::new("for")),
            Arc::new(PrintlnPostfixTemplate::default()),
            Arc::new(DbgPostfixTemplate::new()),
            Arc::new(DbgrPostfixTemplate::new()),
            Arc::new(OkPostfixTemplate::new()),
            Arc::new(SomePostfixTemplate::new()),
            Arc::new(ErrPostfixTemplate::new()),
            Arc::new(WrapTypePathPostfixTemplate::new()),
            Arc::new(SlicePostfixTemplate::new("slice")),
            Arc::new(SlicePostfixTemplate::new("sublist")),
        ];
        RsPostfixTemplateProvider { templates }
    }
}

impl Default for RsPostfixTemplateProvider {
    fn default() -> RsPostfixTemplateProvider {
        RsPostfixTemplateProvider::new()
    }
}

impl PostfixTemplateProvider for RsPostfixTemplateProvider {
    fn presentable_name(&self) -> String {
        RsLanguage::DISPLAY_NAME.to_owned()
    }

    fn templates(&self) -> &[Arc<dyn PostfixTemplate>] {
        &self.templates
    }

    fn is_terminal_symbol(&self, current_char: char) -> bool {
        current_char == '.' || current_char == '!'
    }

    fn pre_expand(&self, _db: &RoverDb, _file: &RsFileBase, _editor: &mut Editor) {}

    fn after_expand(&self, _db: &RoverDb, _file: &RsFileBase, _editor: &mut Editor) {}

    fn pre_check(
        &self,
        _db: &RoverDb,
        copy_file: RsFileBase,
        _real_editor: &Editor,
        _current_offset: TextSize,
    ) -> RsFileBase {
        copy_file
    }

    /// Reads a user-defined template: its live template, expression conditions and whether it
    /// applies to the topmost expression.
    fn read_external_template(
        self: Arc<Self>,
        id: &str,
        name: &str,
        template: &SettingsElement,
    ) -> Option<Arc<dyn PostfixTemplate>> {
        let live_template = template.attribute_value(TEMPLATE_VALUE_ATTR)?;
        let conditions = read_external_conditions(template);
        let use_topmost_expression = template
            .attribute_value(TOPMOST_ATTR)
            .is_some_and(|it| it.eq_ignore_ascii_case("true"));
        let provider: Arc<dyn PostfixTemplateProvider> = self;
        Some(Arc::new(ExternalPostfixTemplate::new(
            RsEditablePostfixTemplate::new(
                id,
                name,
                live_template,
                "",
                conditions,
                use_topmost_expression,
                provider,
            ),
        )))
    }

    /// Writes user-defined templates only; built-in ones are not serialized.
    fn write_external_template(
        &self,
        template: &dyn PostfixTemplate,
        parent_element: &mut SettingsElement,
    ) {
        let Some(template) = template
            .as_any()
            .downcast_ref::<ExternalPostfixTemplate>()
            .map(|it| &it.template)
        else {
            return;
        };
        parent_element.set_attribute(
            TOPMOST_ATTR,
            &template.is_use_topmost_expression().to_string(),
        );
        write_external_conditions(template, parent_element);
        parent_element.set_attribute(
            TEMPLATE_VALUE_ATTR,
            template.live_template().string_template(),
        );
    }
}

/// Reads the conditions stored by [`write_external_conditions`], which flattens the condition
/// elements into the attributes `condition.<index>.<attribute>`.
fn read_external_conditions(
    template: &SettingsElement,
) -> FxHashSet<RsPostfixTemplateExpressionCondition> {
    let mut conditions = FxHashSet::default();
    for index in 0.. {
        let mut condition = SettingsElement::new();
        for attribute in CONDITION_ATTRS {
            if let Some(value) = template.attribute_value(&format!("condition.{index}.{attribute}"))
            {
                condition.set_attribute(attribute, value);
            }
        }
        if condition.attribute_value(CONDITION_ATTRS[0]).is_none() {
            break;
        }
        conditions.extend(RsPostfixTemplateExpressionCondition::read_external(
            &condition,
        ));
    }
    conditions
}

fn write_external_conditions(
    template: &RsEditablePostfixTemplate,
    parent_element: &mut SettingsElement,
) {
    let mut conditions: Vec<_> = template.expression_conditions().iter().collect();
    conditions.sort_by_key(|it| (it.expression_type().id(), it.user_entered_type_name()));
    for (index, condition) in conditions.into_iter().enumerate() {
        let mut element = SettingsElement::new();
        PostfixTemplateExpressionCondition::<PsiNode<RsExpr>>::serialize_to(
            condition,
            &mut element,
        );
        for attribute in CONDITION_ATTRS {
            if let Some(value) = element.attribute_value(attribute) {
                parent_element.set_attribute(&format!("condition.{index}.{attribute}"), value);
            }
        }
    }
}

/// A user-defined template read from the settings, expanded like [`StringBasedPostfixTemplate`]s
/// with `$EXPR$` bound to the text of the expression.
struct ExternalPostfixTemplate {
    template: RsEditablePostfixTemplate,
    expansion: ExternalTemplateExpansion,
}

impl ExternalPostfixTemplate {
    fn new(template: RsEditablePostfixTemplate) -> ExternalPostfixTemplate {
        ExternalPostfixTemplate {
            expansion: ExternalTemplateExpansion {
                selector: ExternalTemplateSelector(template.clone()),
                template: template.clone(),
            },
            template,
        }
    }
}

impl PostfixTemplate for ExternalPostfixTemplate {
    fn id(&self) -> String {
        self.template.id().to_owned()
    }

    fn presentable_name(&self) -> &str {
        self.template.name()
    }

    fn example(&self) -> &str {
        self.template.example()
    }

    fn is_builtin(&self) -> bool {
        self.template.is_builtin()
    }

    fn is_applicable(
        &self,
        db: &RoverDb,
        context: &PsiNode<RsNode>,
        copy_document: &Document,
        new_offset: TextSize,
    ) -> bool {
        self.expansion
            .selector()
            .has_expression(db, context, copy_document, new_offset)
    }

    fn expand(&self, ctx: &mut ActionContext<'_>, context: &PsiNode<RsNode>) {
        PostfixTemplate::expand(&self.expansion, ctx, context);
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

struct ExternalTemplateSelector(RsEditablePostfixTemplate);

impl PostfixTemplateExpressionSelector for ExternalTemplateSelector {
    fn has_expression(
        &self,
        db: &RoverDb,
        context: &PsiNode<RsNode>,
        copy_document: &Document,
        new_offset: TextSize,
    ) -> bool {
        !self
            .0
            .get_expressions(db, context, copy_document, new_offset)
            .is_empty()
    }

    fn get_expressions(
        &self,
        db: &RoverDb,
        context: &PsiNode<RsNode>,
        document: &Document,
        offset: TextSize,
    ) -> Vec<PsiNode<RsNode>> {
        self.0.get_expressions(db, context, document, offset)
    }

    fn render(&self, db: &RoverDb, element: &PsiNode<RsNode>) -> String {
        element.text(db)
    }
}

struct ExternalTemplateExpansion {
    template: RsEditablePostfixTemplate,
    selector: ExternalTemplateSelector,
}

impl PostfixTemplateWithExpressionSelector for ExternalTemplateExpansion {
    fn presentable_name(&self) -> &str {
        self.template.name()
    }

    fn example(&self) -> &str {
        self.template.example()
    }

    fn selector(&self) -> &dyn PostfixTemplateExpressionSelector {
        &self.selector
    }

    fn expand_for_choose_expression(
        &self,
        ctx: &mut ActionContext<'_>,
        expression: &PsiNode<RsNode>,
    ) {
        self.expand_string_based(ctx, expression);
    }
}

impl StringBasedPostfixTemplate for ExternalTemplateExpansion {
    const EXPR: &'static str = "EXPR";

    fn get_template_string(&self, _db: &RoverDb, _element: &PsiNode<RsNode>) -> String {
        self.template.live_template().string_template().to_owned()
    }

    fn set_variables(
        &self,
        template: &mut TemplateImpl,
        _db: &RoverDb,
        _element: &PsiNode<RsNode>,
    ) {
        for variable in self.template.live_template().variables() {
            template.add_variable(
                &variable.name,
                variable.default_value.clone(),
                variable.always_stop_at,
            );
        }
    }

    fn get_element_to_remove(&self, db: &RoverDb, expr: &PsiNode<RsNode>) -> PsiNode<RsNode> {
        self.template.get_element_to_remove(db, expr)
    }

    fn should_reformat(&self) -> bool {
        self.template.live_template().is_to_reformat()
    }
}

pub struct LetPostfixTemplate {
    selector: RsExprParentsSelector,
}

impl LetPostfixTemplate {
    pub fn new() -> LetPostfixTemplate {
        LetPostfixTemplate {
            selector: RsExprParentsSelector::default(),
        }
    }
}

impl Default for LetPostfixTemplate {
    fn default() -> LetPostfixTemplate {
        LetPostfixTemplate::new()
    }
}

impl PostfixTemplateWithExpressionSelector for LetPostfixTemplate {
    fn presentable_name(&self) -> &str {
        "let"
    }

    fn example(&self) -> &str {
        "let name = expr;"
    }

    fn selector(&self) -> &dyn PostfixTemplateExpressionSelector {
        &self.selector
    }

    fn expand_for_choose_expression(
        &self,
        ctx: &mut ActionContext<'_>,
        expression: &PsiNode<RsNode>,
    ) {
        let db = ctx.db;
        let Some(expr) = expression.cast::<RsExpr>() else {
            return;
        };
        let Some(file) = expr.containing_file(db) else {
            return;
        };
        let Some(editor) = ctx.editor.as_deref_mut() else {
            return;
        };
        let mut no_ui = NoRefactoringUi;
        let ui: &mut dyn RefactoringUi = match ctx.ui.as_deref_mut() {
            Some(ui) => ui,
            None => &mut no_ui,
        };
        let mut refactoring_ctx = RefactoringContext::new(db, editor, file, ui);
        refactoring_ctx.transaction =
            std::mem::replace(&mut ctx.transaction, PsiTransaction::new());
        extract_expression(
            &mut refactoring_ctx,
            &expr,
            true,
            &RsBundle::message("command.name.postfix.let.template", &[]),
        );
        ctx.transaction = refactoring_ctx.transaction;
    }
}

/// The user interface of a template expanded without one: every question is cancelled.
struct NoRefactoringUi;

impl RefactoringUi for NoRefactoringUi {
    fn request(&mut self, _data: RefactoringPrepareData) -> Option<RefactoringUserInput> {
        None
    }

    fn confirm_conflicts(&mut self, _conflicts: &[RefactoringConflict]) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn templates_without_live_template_are_not_read() {
        let provider = Arc::new(RsPostfixTemplateProvider::new());
        assert!(
            provider
                .read_external_template("id", "name", &SettingsElement::new())
                .is_none()
        );
    }
}
