//! The custom postfix templates of the application, IntelliJ's `PostfixTemplateStorage`, the
//! templates available to a provider and the round trip of a template through its persisted
//! state.

use std::any::Any;
use std::sync::Arc;

use parking_lot::Mutex;
use rover_base::text::TextSize;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_db::RoverDb;
use rover_db::edit::Document;
use rover_ide::framework::ActionContext;
use rover_ide::template::postfix::editable::{
    PostfixTemplateExpressionCondition, RsPostfixTemplateExpressionCondition, SettingsElement,
};
use rover_ide::template::postfix::{
    PostfixTemplate, PostfixTemplateProvider, RsPostfixTemplateProvider,
};
use rover_syntax::generated::nodes::RsExpr;
use rover_test_harness::hooks::{HookError, HookResult, PostfixTemplateData};
use rustc_hash::FxHashMap;

use super::postfix::providers;

const PROVIDER_ATTR_NAME: &str = "provider";
const ID_ATTR_NAME: &str = "id";
const KEY_ATTR_NAME: &str = "key";
const BUILTIN_ATTR_NAME: &str = "builtin";

/// The attributes `RsPostfixTemplateProvider.write_external_template` stores a user-defined
/// template in.
const TOPMOST_ATTR: &str = "topmost";
const TEMPLATE_VALUE_ATTR: &str = "template.value";
const CONDITION_ATTRS: [&str; 2] =
    [
        <RsPostfixTemplateExpressionCondition as PostfixTemplateExpressionCondition<
            PsiNode<RsExpr>,
        >>::ID_ATTR,
        RsPostfixTemplateExpressionCondition::USER_ENTERED_TYPE_NAME_ATTRIBUTE,
    ];

fn failed(message: impl std::fmt::Display) -> HookError {
    HookError::Failed(message.to_string())
}

/// A template delegating to another one under its own id, name and key, IntelliJ's
/// `PostfixTemplateWrapper`.
struct PostfixTemplateWrapper {
    id: String,
    name: String,
    key: String,
    delegate: Arc<dyn PostfixTemplate>,
}

impl PostfixTemplateWrapper {
    fn new(
        id: &str,
        name: &str,
        key: &str,
        delegate: Arc<dyn PostfixTemplate>,
    ) -> PostfixTemplateWrapper {
        PostfixTemplateWrapper {
            id: id.to_owned(),
            name: name.to_owned(),
            key: key.to_owned(),
            delegate,
        }
    }

    fn wrapping(delegate: Arc<dyn PostfixTemplate>) -> PostfixTemplateWrapper {
        PostfixTemplateWrapper::new(
            &delegate.id(),
            delegate.presentable_name(),
            &delegate.key(),
            delegate.clone(),
        )
    }
}

impl PostfixTemplate for PostfixTemplateWrapper {
    fn id(&self) -> String {
        self.id.clone()
    }

    fn presentable_name(&self) -> &str {
        &self.name
    }

    fn key(&self) -> String {
        self.key.clone()
    }

    fn example(&self) -> &str {
        self.delegate.example()
    }

    fn start_in_write_action(&self) -> bool {
        self.delegate.start_in_write_action()
    }

    fn is_builtin(&self) -> bool {
        self.delegate.is_builtin()
    }

    fn is_editable(&self) -> bool {
        self.delegate.is_editable()
    }

    fn is_applicable(
        &self,
        db: &RoverDb,
        context: &PsiNode<RsNode>,
        copy_document: &Document,
        new_offset: TextSize,
    ) -> bool {
        self.delegate
            .is_applicable(db, context, copy_document, new_offset)
    }

    fn expand(&self, ctx: &mut ActionContext<'_>, context: &PsiNode<RsNode>) {
        self.delegate.expand(ctx, context);
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// A template overriding a built-in one, IntelliJ's `PostfixChangedBuiltinTemplate`.
struct PostfixChangedBuiltinTemplate {
    wrapper: PostfixTemplateWrapper,
    builtin_template: Arc<dyn PostfixTemplate>,
}

impl PostfixChangedBuiltinTemplate {
    fn new(
        template: Arc<dyn PostfixTemplate>,
        builtin_template: Arc<dyn PostfixTemplate>,
    ) -> PostfixChangedBuiltinTemplate {
        PostfixChangedBuiltinTemplate {
            wrapper: PostfixTemplateWrapper::wrapping(template),
            builtin_template,
        }
    }

    fn delegate(&self) -> &Arc<dyn PostfixTemplate> {
        &self.wrapper.delegate
    }
}

impl PostfixTemplate for PostfixChangedBuiltinTemplate {
    fn id(&self) -> String {
        self.wrapper.id()
    }

    fn presentable_name(&self) -> &str {
        self.wrapper.presentable_name()
    }

    fn key(&self) -> String {
        self.wrapper.key()
    }

    fn example(&self) -> &str {
        self.wrapper.example()
    }

    fn start_in_write_action(&self) -> bool {
        self.wrapper.start_in_write_action()
    }

    fn is_builtin(&self) -> bool {
        true
    }

    fn is_editable(&self) -> bool {
        self.wrapper.is_editable()
    }

    fn is_applicable(
        &self,
        db: &RoverDb,
        context: &PsiNode<RsNode>,
        copy_document: &Document,
        new_offset: TextSize,
    ) -> bool {
        self.wrapper
            .is_applicable(db, context, copy_document, new_offset)
    }

    fn expand(&self, ctx: &mut ActionContext<'_>, context: &PsiNode<RsNode>) {
        self.wrapper.expand(ctx, context);
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// The custom postfix templates by provider id and their persisted state, the `template`
/// children of the state element.
struct PostfixTemplateStorage {
    template_providers: FxHashMap<String, Arc<dyn PostfixTemplateProvider>>,
    templates: FxHashMap<String, Vec<Arc<dyn PostfixTemplate>>>,
    unloaded_templates: Vec<SettingsElement>,
}

impl PostfixTemplateStorage {
    fn new() -> PostfixTemplateStorage {
        PostfixTemplateStorage {
            template_providers: providers()
                .into_iter()
                .map(|provider| (provider.id(), provider))
                .collect(),
            templates: FxHashMap::default(),
            unloaded_templates: Vec::new(),
        }
    }

    fn templates(&self, provider: &dyn PostfixTemplateProvider) -> Vec<Arc<dyn PostfixTemplate>> {
        self.templates
            .get(&provider.id())
            .cloned()
            .unwrap_or_default()
    }

    fn set_templates(
        &mut self,
        provider: &Arc<dyn PostfixTemplateProvider>,
        templates: Vec<Arc<dyn PostfixTemplate>>,
    ) {
        self.template_providers
            .entry(provider.id())
            .or_insert_with(|| provider.clone());
        self.templates.insert(provider.id(), templates);
    }

    fn load_state(&mut self, state: &[SettingsElement]) {
        self.templates.clear();
        for template_element in state {
            let provider = template_element
                .attribute_value(PROVIDER_ATTR_NAME)
                .and_then(|id| self.template_providers.get(id))
                .cloned();
            let Some(provider) = provider else {
                self.unloaded_templates.push(template_element.clone());
                continue;
            };
            let template_id = template_element
                .attribute_value(ID_ATTR_NAME)
                .unwrap_or_default();
            let key = template_element
                .attribute_value(KEY_ATTR_NAME)
                .unwrap_or_default();
            let template_name = key.strip_prefix('.').unwrap_or(key);
            if template_id.is_empty() || template_name.is_empty() {
                continue;
            }

            let external_template = provider.clone().read_external_template(
                template_id,
                template_name,
                template_element,
            );
            let builtin_template = template_element
                .attribute_value(BUILTIN_ATTR_NAME)
                .and_then(|builtin_id| find_builtin_template(builtin_id, &*provider));
            let template: Arc<dyn PostfixTemplate> = match (builtin_template, external_template) {
                (Some(builtin_template), external_template) => {
                    let delegate = external_template.unwrap_or_else(|| {
                        Arc::new(PostfixTemplateWrapper::new(
                            template_id,
                            template_name,
                            &format!(".{template_name}"),
                            builtin_template.clone(),
                        ))
                    });
                    Arc::new(PostfixChangedBuiltinTemplate::new(
                        delegate,
                        builtin_template,
                    ))
                }
                (None, Some(external_template)) => external_template,
                (None, None) => {
                    self.unloaded_templates.push(template_element.clone());
                    continue;
                }
            };
            self.templates
                .entry(provider.id())
                .or_default()
                .push(template);
        }
    }

    fn state(&self) -> Vec<SettingsElement> {
        let mut state = self.unloaded_templates.clone();
        for (provider_id, templates) in &self.templates {
            let Some(provider) = self.template_providers.get(provider_id) else {
                continue;
            };
            for template in templates {
                let element = match template
                    .as_any()
                    .downcast_ref::<PostfixChangedBuiltinTemplate>()
                {
                    Some(changed) => write_template(
                        &**changed.delegate(),
                        &**provider,
                        Some(&changed.builtin_template.id()),
                    ),
                    None => write_template(&**template, &**provider, None),
                };
                state.push(element);
            }
        }
        state
    }
}

/// The storage of the application, `PostfixTemplateStorage.getInstance()`.
struct ApplicationPostfixTemplateStorage(Mutex<PostfixTemplateStorage>);

/// `PostfixTemplatesUtils.getAvailableTemplates`: the built-in templates of `provider` but those
/// replaced by custom templates, and the custom templates.
pub fn available_templates(
    db: &RoverDb,
    provider: &dyn PostfixTemplateProvider,
) -> Vec<Arc<dyn PostfixTemplate>> {
    let mut result = provider.templates().to_vec();
    let Some(storage) = db.try_service::<ApplicationPostfixTemplateStorage>() else {
        return result;
    };
    for template in storage.0.lock().templates(provider) {
        if let Some(changed) = template
            .as_any()
            .downcast_ref::<PostfixChangedBuiltinTemplate>()
        {
            let builtin_id = changed.builtin_template.id();
            result.retain(|it| it.id() != builtin_id);
        }
        result.push(template);
    }
    result
}

/// `PostfixTemplateStorage.getInstance().setTemplates(RsPostfixTemplateProvider(), templates)`.
pub fn set_custom_templates(db: &RoverDb, templates: &[PostfixTemplateData]) -> HookResult<()> {
    let provider: Arc<dyn PostfixTemplateProvider> = Arc::new(RsPostfixTemplateProvider::new());
    let templates = templates
        .iter()
        .map(|data| template_from_data(&provider, data))
        .collect::<HookResult<Vec<_>>>()?;
    let storage = db.service_or_register(|| {
        Arc::new(ApplicationPostfixTemplateStorage(Mutex::new(
            PostfixTemplateStorage::new(),
        )))
    });
    storage.0.lock().set_templates(&provider, templates);
    Ok(())
}

fn find_builtin_template(
    id: &str,
    provider: &dyn PostfixTemplateProvider,
) -> Option<Arc<dyn PostfixTemplate>> {
    provider
        .templates()
        .iter()
        .find(|template| template.id() == id)
        .cloned()
}

fn write_template(
    template: &dyn PostfixTemplate,
    provider: &dyn PostfixTemplateProvider,
    builtin_id: Option<&str>,
) -> SettingsElement {
    let mut template_element = SettingsElement::new();
    template_element.set_attribute(ID_ATTR_NAME, &template.id());
    template_element.set_attribute(KEY_ATTR_NAME, &template.key());
    template_element.set_attribute(PROVIDER_ATTR_NAME, &provider.id());
    if let Some(builtin_id) = builtin_id {
        template_element.set_attribute(BUILTIN_ATTR_NAME, builtin_id);
    }
    provider.write_external_template(template, &mut template_element);
    template_element
}

/// The user-defined template of `provider` described by `data`, an `RsEditablePostfixTemplate`,
/// wrapped in a `PostfixChangedBuiltinTemplate` if it replaces a built-in template.
fn template_from_data(
    provider: &Arc<dyn PostfixTemplateProvider>,
    data: &PostfixTemplateData,
) -> HookResult<Arc<dyn PostfixTemplate>> {
    let mut element = SettingsElement::new();
    element.set_attribute(TEMPLATE_VALUE_ATTR, &data.template_text);
    element.set_attribute(TOPMOST_ATTR, &data.use_topmost_expression.to_string());
    for (index, condition) in data.conditions.iter().enumerate() {
        let mut condition_element = SettingsElement::new();
        PostfixTemplateExpressionCondition::<PsiNode<RsExpr>>::serialize_to(
            condition,
            &mut condition_element,
        );
        for attribute in CONDITION_ATTRS {
            if let Some(value) = condition_element.attribute_value(attribute) {
                element.set_attribute(&format!("condition.{index}.{attribute}"), value);
            }
        }
    }
    let name = data.key.strip_prefix('.').unwrap_or(&data.key);
    let template = provider
        .clone()
        .read_external_template(&data.id, name, &element)
        .ok_or_else(|| failed(format!("cannot create the postfix template `{}`", data.id)))?;
    match &data.builtin_template_id {
        Some(builtin_id) => {
            let builtin_template = find_builtin_template(builtin_id, &**provider)
                .ok_or_else(|| failed(format!("no built-in postfix template `{builtin_id}`")))?;
            Ok(Arc::new(PostfixChangedBuiltinTemplate::new(
                template,
                builtin_template,
            )))
        }
        None => Ok(template),
    }
}

/// The description of `template`, its user-defined part as written by `provider`.
fn data_from_template(
    provider: &dyn PostfixTemplateProvider,
    template: &Arc<dyn PostfixTemplate>,
) -> PostfixTemplateData {
    let changed = template
        .as_any()
        .downcast_ref::<PostfixChangedBuiltinTemplate>();
    let delegate = changed.map_or(template, PostfixChangedBuiltinTemplate::delegate);
    let mut element = SettingsElement::new();
    provider.write_external_template(&**delegate, &mut element);

    let mut conditions = Vec::new();
    for index in 0.. {
        let mut condition_element = SettingsElement::new();
        for attribute in CONDITION_ATTRS {
            if let Some(value) = element.attribute_value(&format!("condition.{index}.{attribute}"))
            {
                condition_element.set_attribute(attribute, value);
            }
        }
        if condition_element
            .attribute_value(CONDITION_ATTRS[0])
            .is_none()
        {
            break;
        }
        conditions.extend(RsPostfixTemplateExpressionCondition::read_external(
            &condition_element,
        ));
    }

    PostfixTemplateData {
        id: template.id(),
        key: template.key(),
        template_text: element
            .attribute_value(TEMPLATE_VALUE_ATTR)
            .unwrap_or_default()
            .to_owned(),
        example: template.example().to_owned(),
        conditions,
        use_topmost_expression: element
            .attribute_value(TOPMOST_ATTR)
            .is_some_and(|it| it.eq_ignore_ascii_case("true")),
        builtin_template_id: changed.map(|it| it.builtin_template.id()),
        is_builtin: template.is_builtin(),
    }
}

/// Saves `template` with the templates of `RsPostfixTemplateProvider` in a storage, loads its
/// state into another one and returns the first template it has for the provider.
pub fn reload_template(template: &PostfixTemplateData) -> HookResult<PostfixTemplateData> {
    let provider: Arc<dyn PostfixTemplateProvider> = Arc::new(RsPostfixTemplateProvider::new());
    let mut save_storage = PostfixTemplateStorage::new();
    save_storage.set_templates(&provider, vec![template_from_data(&provider, template)?]);
    let mut load_storage = PostfixTemplateStorage::new();
    load_storage.load_state(&save_storage.state());
    let reloaded = load_storage
        .templates(&*provider)
        .into_iter()
        .next()
        .ok_or_else(|| failed("no postfix template after reload"))?;
    Ok(data_from_template(&*provider, &reloaded))
}
