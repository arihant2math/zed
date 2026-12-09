//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/template/postfix/RsPostfixTemplateProvider.kt

use std::any::Any;
use std::sync::Arc;

use rover_base::constants::RsLanguage;
use rover_base::text::TextSize;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::psi::rs_file::RsFileBase;
use rover_db::RoverDb;
use rover_db::edit::Document;

use crate::framework::{ActionContext, Editor};
use crate::template::postfix::editable::SettingsElement;
use crate::template::postfix::{
    AssertPostfixTemplate, DbgPostfixTemplate, DbgrPostfixTemplate, DebugAssertPostfixTemplate,
    DerefPostfixTemplate, ElseExpressionPostfixTemplate, ErrPostfixTemplate,
    IfExpressionPostfixTemplate, IterPostfixTemplate, LambdaPostfixTemplate, MatchPostfixTemplate,
    NotPostfixTemplate, OkPostfixTemplate, ParenPostfixTemplate, PostfixTemplateExpressionSelector,
    PrintlnPostfixTemplate, RefExprPostfixTemplate, RefTypePostfixTemplate,
    RefmExprPostfixTemplate, RefmTypePostfixTemplate, RsExprParentsSelector, SlicePostfixTemplate,
    SomePostfixTemplate, WhileExpressionPostfixTemplate, WhileNotExpressionPostfixTemplate,
    WrapTypePathPostfixTemplate,
};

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
        todo!()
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
        todo!()
    }

    /// Writes user-defined templates only; built-in ones are not serialized.
    fn write_external_template(
        &self,
        template: &dyn PostfixTemplate,
        parent_element: &mut SettingsElement,
    ) {
        todo!()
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
        todo!()
    }
}
