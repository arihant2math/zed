//! The configurations `ConfigurationContext.configurationsFromContext` finds for an element or
//! for selected files, created from the template configuration and written like
//! `RunnerAndConfigurationSettingsImpl.writeScheme`.

use std::cmp::Ordering;

use indexmap::IndexMap;
use rover_base::ids::FileId;
use rover_base::text::TextSize;
use rover_cargo::toolchain::{BacktraceMode, EnvironmentVariablesData, RustChannel};
use rover_core::psi::element::{PsiElement as _, PsiNode, RsNode};
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;
use rover_ide::framework::find_element_at;
use rover_ide::runconfig::command::{
    CargoCommandConfiguration, CargoExecutableRunConfigurationProducer,
    CargoRunConfigurationProducer, ConfigurationContext, ConfigurationFromContext, ContextElement,
    Location,
};
use rover_ide::runconfig::target::BuildTarget;
use rover_ide::runconfig::test::{
    CargoBenchRunConfigurationProducer, CargoTestRunConfigurationProducer,
};
use rover_ide::runconfig::utils::{Element, ElementEnum, UtilsElementExt as _};
use rover_syntax::generated::SyntaxKind;
use rover_test_harness::hooks::{HookError, HookResult, ProducerContext};

use super::resolve::{kind_of_psi_class, rust_root};

const CONFIGURATION_TYPE_ID: &str = "CargoCommandRunConfiguration";
const CONFIGURATION_FACTORY_ID: &str = "Cargo Command";
const BUILD_TASK_PROVIDER_ID: &str = "CARGO.BUILD_TASK_PROVIDER";

/// The configurations created for `context` with the template configuration having the Kotlin
/// property values of `template`, as the XML `RunConfigurationProducerTestBase.check` compares.
pub fn run_configurations_for(
    db: &RoverDb,
    context: ProducerContext<'_>,
    template: &serde_json::Value,
) -> HookResult<String> {
    let template = template_configuration(db, template)?;
    let context = configuration_context(db, context)?;
    let mut root = Element::new("configurations");
    if let Some(configuration) = find_or_create_configuration(&context, &template) {
        root.add_content(write_scheme(&configuration.configuration));
    }
    let mut xml = String::new();
    write_element(&root, 0, &mut xml);
    Ok(xml)
}

/// `CompositeCargoRunConfigurationProducer.findOrCreateConfigurationFromContext`, where every
/// producer starts from a clone of the template, `RunConfigurationProducer.cloneTemplateConfiguration`.
fn find_or_create_configuration(
    context: &ConfigurationContext<'_>,
    template: &CargoCommandConfiguration,
) -> Option<ConfigurationFromContext> {
    context.location.as_ref()?;
    let producers: [&dyn CargoRunConfigurationProducer; 3] = [
        &CargoExecutableRunConfigurationProducer::new(),
        &CargoTestRunConfigurationProducer::new(),
        &CargoBenchRunConfigurationProducer::new(),
    ];
    let mut sorted: Vec<ConfigurationFromContext> = Vec::new();
    for producer in producers {
        let mut configuration = template.clone();
        let mut source_element = context.psi_location().cloned();
        if !producer.setup_configuration_from_context(
            &mut configuration,
            context,
            &mut source_element,
        ) {
            continue;
        }
        let Some(source_element) = source_element else {
            continue;
        };
        let candidate = ConfigurationFromContext::new(configuration, source_element);
        let index = sorted
            .iter()
            .rposition(|it| {
                ConfigurationFromContext::compare(context.db, it, &candidate) != Ordering::Greater
            })
            .map_or(0, |it| it + 1);
        sorted.insert(index, candidate);
    }
    let mut preferred = sorted.into_iter().next()?;
    if Location::from_psi_element(context.db, preferred.source_element.clone()).is_some() {
        context.set_unique_name_if_needed(&mut preferred.configuration);
    }
    Some(preferred)
}

fn configuration_context<'db>(
    db: &'db RoverDb,
    context: ProducerContext<'_>,
) -> HookResult<ConfigurationContext<'db>> {
    let (element, selected_elements) = match context {
        ProducerContext::Element {
            file,
            offset,
            ancestor,
        } => {
            let leaf = leaf_at(db, file, offset)?
                .ok_or_else(|| HookError::Failed("no element at the caret".to_owned()))?;
            let element = match ancestor {
                None => leaf,
                Some(psi_class) => {
                    let is_instance = psi_class_matcher(psi_class)?;
                    leaf.ancestors(db).find(is_instance).ok_or_else(|| {
                        HookError::Failed(format!(
                            "Failed to find element of `{psi_class}` class at caret"
                        ))
                    })?
                }
            };
            (Some(element), None)
        }
        ProducerContext::Files { editor, files } => {
            let selected = files
                .iter()
                .map(|path| {
                    let file = db
                        .vfs()
                        .find_file(path)
                        .ok_or_else(|| HookError::Failed(format!("no file {path}")))?
                        .file_id();
                    selected_element(db, file)
                })
                .collect::<HookResult<Vec<_>>>()?;
            let leaf = selected_leaf(db, editor.file_id(), editor.caret_offset())?;
            (leaf, Some(selected))
        }
    };
    let location = element.and_then(|it| Location::from_psi_element(db, ContextElement::Node(it)));
    Ok(ConfigurationContext::new(
        db,
        location,
        selected_elements,
        Vec::new(),
    ))
}

/// The element at the caret of the editor, `ConfigurationContext.getSelectedPsiElement`.
fn selected_leaf(
    db: &RoverDb,
    file: FileId,
    offset: TextSize,
) -> HookResult<Option<PsiNode<RsNode>>> {
    if let Some(leaf) = leaf_at(db, file, offset)? {
        return Ok(Some(leaf));
    }
    let text_len = db.file_text(file).map_or(0, |it| it.len());
    if offset > TextSize::new(0) && usize::from(offset) == text_len {
        return leaf_at(db, file, offset - TextSize::new(1));
    }
    Ok(None)
}

/// The leaf at `offset`, `PsiFile.findElementAt`, as the node holding it.
fn leaf_at(db: &RoverDb, file: FileId, offset: TextSize) -> HookResult<Option<PsiNode<RsNode>>> {
    let root = rust_root(db, file)?;
    Ok(find_element_at(&root, offset)
        .and_then(|token| token.parent())
        .map(|node| PsiNode::new(RsNode::from(node))))
}

/// A selected file or directory, `LangDataKeys.PSI_ELEMENT_ARRAY`.
fn selected_element(db: &RoverDb, file: FileId) -> HookResult<ContextElement> {
    if db.vfs().is_directory(file) {
        return Ok(ContextElement::Directory(file));
    }
    let file = RsFile::from_file_id(db, file)
        .ok_or_else(|| HookError::Failed("a selected file is not a Rust file".to_owned()))?;
    Ok(ContextElement::Node(file.psi()))
}

/// Whether a node is an instance of the PSI class `psi_class`, e.g. `RsFunction` or `RsMod`.
fn psi_class_matcher(psi_class: &str) -> HookResult<impl Fn(&PsiNode<RsNode>) -> bool> {
    let kinds =
        match psi_class {
            "RsFile" => vec![SyntaxKind::FILE],
            "RsMod" => vec![SyntaxKind::FILE, SyntaxKind::MOD_ITEM],
            "RsDocCodeFence" => vec![SyntaxKind::DOC_CODE_FENCE],
            _ => vec![kind_of_psi_class(psi_class).ok_or_else(|| {
                HookError::Unsupported(format!("unknown PSI class `{psi_class}`"))
            })?],
        };
    Ok(move |node: &PsiNode<RsNode>| kinds.contains(&node.kind()))
}

/// `RunManager.getConfigurationTemplate`, modified with the values of Kotlin properties of
/// `CargoCommandConfiguration`.
fn template_configuration(
    db: &RoverDb,
    values: &serde_json::Value,
) -> HookResult<CargoCommandConfiguration> {
    let values = values
        .as_object()
        .ok_or_else(|| HookError::Failed("the template values are not an object".to_owned()))?;
    let mut configuration = CargoCommandConfiguration::new(db, "");
    for (property, value) in values {
        match property.as_str() {
            "name" => configuration.name = string_value(property, value)?,
            "command" => configuration.command = string_value(property, value)?,
            "workingDirectory" => {
                configuration.working_directory =
                    optional_string_value(property, value)?.map(Into::into);
            }
            "emulateTerminal" => configuration.emulate_terminal = bool_value(property, value)?,
            "channel" => configuration.channel = enum_value::<RustChannel>(property, value)?,
            "requiredFeatures" => configuration.required_features = bool_value(property, value)?,
            "allFeatures" => configuration.all_features = bool_value(property, value)?,
            "withSudo" => configuration.with_sudo = bool_value(property, value)?,
            "buildTarget" => {
                configuration.build_target = match string_value(property, value)?.as_str() {
                    "LOCAL" => BuildTarget::Local,
                    "REMOTE" => BuildTarget::Remote,
                    _ => return Err(invalid_value(property, value)),
                };
            }
            "backtrace" => configuration.backtrace = enum_value::<BacktraceMode>(property, value)?,
            "env" => configuration.env = environment_variables(value)?,
            "isRedirectInput" => configuration.set_redirect_input(bool_value(property, value)?),
            "redirectInputPath" => {
                configuration.set_redirect_input_path(optional_string_value(property, value)?);
            }
            "defaultTargetName" => {
                configuration.set_default_target_name(optional_string_value(property, value)?);
            }
            _ => {
                return Err(HookError::Unsupported(format!(
                    "unknown `CargoCommandConfiguration` property `{property}`"
                )));
            }
        }
    }
    Ok(configuration)
}

/// `EnvironmentVariablesData.create(envs, passParentEnvs)`.
fn environment_variables(value: &serde_json::Value) -> HookResult<EnvironmentVariablesData> {
    let envs = value
        .get("envs")
        .and_then(serde_json::Value::as_object)
        .ok_or_else(|| invalid_value("env", value))?
        .iter()
        .map(|(name, value)| Ok((name.clone(), string_value(name, value)?)))
        .collect::<HookResult<IndexMap<_, _>>>()?;
    let pass_parent_envs = match value.get("passParentEnvs") {
        Some(it) => bool_value("passParentEnvs", it)?,
        None => true,
    };
    Ok(EnvironmentVariablesData::create(envs, pass_parent_envs))
}

fn invalid_value(property: &str, value: &serde_json::Value) -> HookError {
    HookError::Failed(format!("invalid value of `{property}`: {value}"))
}

fn string_value(property: &str, value: &serde_json::Value) -> HookResult<String> {
    value
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| invalid_value(property, value))
}

fn optional_string_value(property: &str, value: &serde_json::Value) -> HookResult<Option<String>> {
    match value {
        serde_json::Value::Null => Ok(None),
        _ => string_value(property, value).map(Some),
    }
}

fn bool_value(property: &str, value: &serde_json::Value) -> HookResult<bool> {
    value
        .as_bool()
        .ok_or_else(|| invalid_value(property, value))
}

fn enum_value<E: ElementEnum>(property: &str, value: &serde_json::Value) -> HookResult<E> {
    let name = string_value(property, value)?;
    E::VARIANTS
        .iter()
        .copied()
        .find(|it| it.constant_name() == name)
        .ok_or_else(|| invalid_value(property, value))
}

/// `RunnerAndConfigurationSettingsImpl.writeScheme` of a configuration with the default
/// before-run task, building with Cargo.
fn write_scheme(configuration: &CargoCommandConfiguration) -> Element {
    let mut element = Element::new("configuration");
    element.set_attribute("name", &configuration.name);
    element.set_attribute("type", CONFIGURATION_TYPE_ID);
    element.set_attribute("factoryName", CONFIGURATION_FACTORY_ID);
    write_external(configuration, &mut element);

    let mut method = Element::new("method");
    method.set_attribute("v", "2");
    let mut build_task = Element::new("option");
    build_task.set_attribute("name", BUILD_TASK_PROVIDER_ID);
    build_task.set_attribute("enabled", "true");
    method.add_content(build_task);
    element.add_content(method);
    element
}

/// `CargoCommandConfiguration.writeExternal`.
fn write_external(configuration: &CargoCommandConfiguration, element: &mut Element) {
    element.write_string("command", &configuration.command);
    element.write_path(
        "workingDirectory",
        configuration.working_directory.as_deref(),
    );
    element.write_bool("emulateTerminal", configuration.emulate_terminal);
    element.write_enum("channel", configuration.channel);
    element.write_bool("requiredFeatures", configuration.required_features);
    element.write_bool("allFeatures", configuration.all_features);
    element.write_bool("withSudo", configuration.with_sudo);
    let build_target = match configuration.build_target {
        BuildTarget::Local => "LOCAL",
        BuildTarget::Remote => "REMOTE",
    };
    element.write_string("buildTarget", build_target);
    element.write_enum("backtrace", configuration.backtrace);
    write_environment_variables(&configuration.env, element);
    element.write_bool("isRedirectInput", configuration.is_redirect_input());
    element.write_string(
        "redirectInputPath",
        configuration.redirect_input_path().unwrap_or_default(),
    );
}

/// `EnvironmentVariablesData.writeExternal`.
fn write_environment_variables(env: &EnvironmentVariablesData, parent: &mut Element) {
    let mut envs = Element::new("envs");
    if !env.is_pass_parent_envs {
        envs.set_attribute("pass-parent-envs", "false");
    }
    for (name, value) in &env.envs {
        let mut env = Element::new("env");
        env.set_attribute("name", name);
        env.set_attribute("value", value);
        envs.add_content(env);
    }
    parent.add_content(envs);
}

/// `JDOMUtil.writeElement`: pretty-printed with two space indents and `\n` line separators.
fn write_element(element: &Element, depth: usize, out: &mut String) {
    let indent = "  ".repeat(depth);
    out.push_str(&indent);
    out.push('<');
    out.push_str(&element.name);
    for (name, value) in &element.attributes {
        out.push(' ');
        out.push_str(name);
        out.push_str("=\"");
        escape_attribute(value, out);
        out.push('"');
    }
    if element.children.is_empty() {
        out.push_str(" />");
        return;
    }
    out.push('>');
    for child in &element.children {
        out.push('\n');
        write_element(child, depth + 1, out);
    }
    out.push('\n');
    out.push_str(&indent);
    out.push_str("</");
    out.push_str(&element.name);
    out.push('>');
}

/// `JDOMUtil.escapeText(text, false, true)`.
fn escape_attribute(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '\n' => out.push_str("&#10;"),
            '\r' => out.push_str("&#13;"),
            '\t' => out.push_str("&#9;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '&' => out.push_str("&amp;"),
            _ => out.push(c),
        }
    }
}
