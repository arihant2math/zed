//! The change signature refactoring as `RsChangeSignatureTest` drives it: the mocked dialog of
//! `withMockChangeFunctionSignature` modifies the `RsChangeFunctionSignatureConfig` directly,
//! then `runChangeSignatureRefactoring` runs the processor on it.

use rover_base::text::{TextRange, TextSize};
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{RsAbstractableExt, RsAbstractableOwner, RsNamedElement};
use rover_core::psi::rs_code_fragment::RsCodeFragment;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_ide::framework::{RefactoringContext, RefactoringHandler, find_element_at};
use rover_ide::refactoring::change_signature::{
    Parameter, ParameterProperty, RsChangeFunctionSignatureConfig, RsChangeSignatureHandler,
    RsChangeSignatureProcessor, RsChangeSignatureUsageProcessor,
};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsExpr, RsFunction, RsTypeReference};
use rover_syntax::red::SyntaxNode;
use rover_test_harness::hooks::{HookError, HookResult};
use serde_json::Value;

fn failed(message: impl std::fmt::Display) -> HookError {
    HookError::Failed(message.to_string())
}

/// `checkEditorAction(code, expected, "ChangeSignature")` under
/// `withMockChangeFunctionSignature`: applies the `edits` of `options` to the config of the
/// function at the caret, see [`apply_edit`].
pub fn change_signature(ctx: &mut RefactoringContext<'_>, options: &Value) -> HookResult<()> {
    let edits = options
        .get("edits")
        .and_then(Value::as_array)
        .ok_or_else(|| failed("no `edits` option"))?;
    let db = ctx.db;
    let root = ctx
        .file
        .as_file()
        .ok_or_else(|| failed("not a Rust file"))?
        .syntax_node(db)
        .syntax()
        .clone();
    let offset = ctx.editor.caret_offset();
    let target = [Some(offset), offset.checked_sub(TextSize::new(1))]
        .into_iter()
        .flatten()
        .filter_map(|offset| find_element_at(&root, offset))
        .find_map(|leaf| RsChangeSignatureHandler.find_target_member(db, &leaf))
        .map(|function| super_method(db, &function).unwrap_or(function))
        .filter(|function| RsChangeSignatureHandler::is_change_signature_available(db, function));
    let Some(function) = target else {
        // The handler reports why the signature cannot be changed.
        RsChangeSignatureHandler.invoke(ctx);
        return Ok(());
    };
    let mut config = RsChangeFunctionSignatureConfig::create(db, &function);
    for edit in edits {
        apply_edit(&root, &mut config, edit)?;
    }
    let processor = RsChangeSignatureProcessor::new(config.create_change_info(true));
    let usages = processor.find_usages(db);
    let conflicts =
        RsChangeSignatureUsageProcessor.find_conflicts(db, &processor.change_info, &usages);
    if !ctx.check_conflicts(conflicts) {
        return Ok(());
    }
    processor
        .perform_refactoring(db, &mut ctx.transaction, &usages)
        .and_then(|()| ctx.commit())
        .map_err(|error| failed(format!("cannot change the signature: {error}")))
}

/// `getSuperMethod` answered with "yes": the trait method `function` implements.
fn super_method(db: &RoverDb, function: &PsiNode<RsFunction>) -> Option<PsiNode<RsFunction>> {
    let super_method = function.super_item(db)?.psi().cast::<RsFunction>()?;
    function.name(db)?;
    let RsAbstractableOwner::Trait(trait_) = super_method.owner(db) else {
        return None;
    };
    trait_.name(db)?;
    Some(super_method)
}

/// Applies one modification of the config:
/// - `{"name": "bar"}`, `{"visibility": "pub"}` (`createVisibility`, `""` for `null`),
///   `{"returnType": type}`, `{"isAsync": true}`, `{"isUnsafe": false}`;
/// - `{"add": parameter, "index": 1}` (at the end without `index`), `{"set": parameter,
///   "index": 0}`, `{"removeAt": 0}`, `{"removeLast": true}`, `{"clear": true}`,
///   `{"swap": [0, 1]}`, `{"copy": 1, "index": 0}`, `{"pattern": "x", "index": 0}` and
///   `{"type": type, "index": 0}`;
///
/// where a parameter is `{"pattern": "x", "type": type, "defaultValue": expr}` and
/// - a type is `"u32"` (`createType`), `{"text": "S", "context": [start, end]}`
///   (`referToType` with the element at the range as the context) or `{"at": [start, end]}`
///   (the type reference at the range of the file);
/// - an expression is `""` (none), `"1"` (`createExpr`) or `{"text": "S", "context": [start,
///   end]}` (`createExprWithContext`), the context being `"function"` for the changed function.
fn apply_edit(
    root: &SyntaxNode,
    config: &mut RsChangeFunctionSignatureConfig,
    edit: &Value,
) -> HookResult<()> {
    let factory = RsPsiFactory::new();
    let index = || {
        edit.get("index")
            .and_then(Value::as_u64)
            .map(|it| it as usize)
            .ok_or_else(|| failed(format!("`{edit}` needs an index")))
    };
    let check_index = |index: usize, len: usize| {
        if index < len {
            Ok(index)
        } else {
            Err(failed(format!("no parameter {index} for `{edit}`")))
        }
    };
    let len = config.parameters.len();
    if let Some(name) = edit.get("name").and_then(Value::as_str) {
        config.name = name.to_owned();
    } else if let Some(visibility) = edit.get("visibility").and_then(Value::as_str) {
        config.visibility =
            (!visibility.is_empty()).then(|| PsiNode::new(factory.create_vis(visibility)));
    } else if let Some(return_type) = edit.get("returnType") {
        let return_type = type_reference(root, config, return_type)?;
        config.return_type_display = Some(return_type);
    } else if let Some(is_async) = edit.get("isAsync").and_then(Value::as_bool) {
        config.is_async = is_async;
    } else if let Some(is_unsafe) = edit.get("isUnsafe").and_then(Value::as_bool) {
        config.is_unsafe = is_unsafe;
    } else if let Some(added) = edit.get("add") {
        let index = match edit.get("index") {
            Some(_) => check_index(index()?, len + 1)?,
            None => len,
        };
        let added = parameter(root, config, added)?;
        config.parameters.insert(index, added);
    } else if let Some(value) = edit.get("set") {
        let index = check_index(index()?, len)?;
        let parameter = parameter(root, config, value)?;
        config.parameters[index] = parameter;
    } else if let Some(index) = edit.get("removeAt").and_then(Value::as_u64) {
        config.parameters.remove(check_index(index as usize, len)?);
    } else if edit.get("removeLast").is_some() {
        config.parameters.pop();
    } else if edit.get("clear").is_some() {
        config.parameters.clear();
    } else if let Some([a, b]) = edit
        .get("swap")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
    {
        let index = |it: &Value| {
            it.as_u64()
                .ok_or_else(|| failed(format!("bad index in `{edit}`")))
                .and_then(|it| check_index(it as usize, len))
        };
        config.parameters.swap(index(a)?, index(b)?);
    } else if let Some(from) = edit.get("copy").and_then(Value::as_u64) {
        let from = check_index(from as usize, len)?;
        let to = check_index(index()?, len)?;
        config.parameters[to] = config.parameters[from].clone();
    } else if let Some(pattern) = edit.get("pattern").and_then(Value::as_str) {
        let index = check_index(index()?, len)?;
        config.parameters[index].pat_text = pattern.to_owned();
    } else if let Some(type_) = edit.get("type") {
        let index = check_index(index()?, len)?;
        let type_ = type_reference(root, config, type_)?;
        config.parameters[index].type_ = ParameterProperty::Valid(type_);
    } else {
        return Err(failed(format!("unknown change signature edit `{edit}`")));
    }
    Ok(())
}

fn parameter(
    root: &SyntaxNode,
    config: &RsChangeFunctionSignatureConfig,
    value: &Value,
) -> HookResult<Parameter> {
    let pattern = value["pattern"]
        .as_str()
        .ok_or_else(|| failed(format!("no pattern in `{value}`")))?;
    let default_value = match value.get("defaultValue") {
        None => ParameterProperty::Empty,
        Some(Value::String(text)) if text.is_empty() => ParameterProperty::Empty,
        Some(value) => ParameterProperty::Valid(expression(root, config, value)?),
    };
    Ok(Parameter::new(
        RsPsiFactory::new(),
        pattern.to_owned(),
        ParameterProperty::Valid(type_reference(root, config, &value["type"])?),
        None,
        default_value,
    ))
}

fn type_reference(
    root: &SyntaxNode,
    config: &RsChangeFunctionSignatureConfig,
    value: &Value,
) -> HookResult<PsiNode<RsTypeReference>> {
    if let Some(text) = value.as_str() {
        return Ok(PsiNode::new(RsPsiFactory::new().create_type(text)));
    }
    if let Some(range) = value.get("at") {
        let range = text_range(range)?;
        return outermost_at(root, range, RsTypeReference::cast)
            .map(PsiNode::new)
            .ok_or_else(|| failed(format!("no type reference at {range:?}")));
    }
    let (text, context) = text_with_context(root, config, value)?;
    RsCodeFragment::new_type_reference(text, context, None)
        .type_reference()
        .ok_or_else(|| failed(format!("`{text}` is not a type")))
}

fn expression(
    root: &SyntaxNode,
    config: &RsChangeFunctionSignatureConfig,
    value: &Value,
) -> HookResult<PsiNode<RsExpr>> {
    if let Some(text) = value.as_str() {
        return Ok(PsiNode::new(RsPsiFactory::new().create_expression(text)));
    }
    let (text, context) = text_with_context(root, config, value)?;
    RsCodeFragment::new_expression(text, context, None)
        .expr()
        .ok_or_else(|| failed(format!("`{text}` is not an expression")))
}

/// The `text` and the `context` element of a code fragment.
fn text_with_context<'v>(
    root: &SyntaxNode,
    config: &RsChangeFunctionSignatureConfig,
    value: &'v Value,
) -> HookResult<(&'v str, AnyRsElement)> {
    let text = value["text"]
        .as_str()
        .ok_or_else(|| failed(format!("no text in `{value}`")))?;
    let context = match &value["context"] {
        Value::String(it) if it == "function" => AnyRsElement::from(config.function.clone()),
        range => {
            let range = text_range(range)?;
            outermost_at(root, range, |node| {
                AnyRsElement::from_psi_node(PsiNode::new(RsNode::from(node)))
            })
            .ok_or_else(|| failed(format!("no element at {range:?}")))?
        }
    };
    Ok((text, context))
}

fn text_range(value: &Value) -> HookResult<TextRange> {
    let offset = |index: usize| {
        value[index]
            .as_u64()
            .and_then(|it| u32::try_from(it).ok())
            .map(TextSize::new)
            .ok_or_else(|| failed(format!("`{value}` is not a `[start, end]` range")))
    };
    Ok(TextRange::new(offset(0)?, offset(1)?))
}

/// The outermost node with exactly `range` for which `cast` succeeds.
fn outermost_at<T>(
    root: &SyntaxNode,
    range: TextRange,
    cast: impl Fn(SyntaxNode) -> Option<T>,
) -> Option<T> {
    let element = root.covering_element(range);
    let first = match element.as_node() {
        Some(node) => node.clone(),
        None => element.parent()?,
    };
    first
        .ancestors()
        .take_while(|node| node.text_range() == range)
        .filter_map(cast)
        .last()
}
