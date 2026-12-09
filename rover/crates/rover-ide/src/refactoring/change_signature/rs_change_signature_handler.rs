//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/changeSignature/RsChangeSignatureHandler.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/changeSignature/RsChangeSignatureDialog.kt

use rover_base::bundle::RsBundle;
use rover_cargo::project::workspace::PackageOrigin;
use rover_core::psi::element::{AnyRsElement, PsiElement, PsiNode};
use rover_core::psi::ext::{
    RsAbstractableExt, RsAbstractableOwner, RsElementExt, RsFunctionExt, RsNamedElement,
    RsReferenceElement,
};
use rover_core::psi::rs_code_fragment::RsCodeFragment;
use rover_core::psi::rs_file::RsFileBase;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsBlock, RsCallExpr, RsExpr, RsFunction, RsMethodCall};
use rover_syntax::names_validator::is_valid_rust_variable_identifier;
use rover_syntax::red::SyntaxToken;

use crate::framework::action::find_element_at;
use crate::framework::editor::Editor;
use crate::framework::editor_ext::EditorExt;
use crate::framework::refactoring::{
    ChangeSignatureData, ChangeSignatureInput, ChangeSignatureParameter, ChangeSignatureUi,
    RefactoringContext, RefactoringHandler,
};
use crate::refactoring::change_signature::{
    Parameter, ParameterProperty, RsChangeFunctionSignatureConfig, RsChangeSignatureProcessor,
    RsChangeSignatureUsageProcessor,
};
use crate::utils::import::ImportUtilsRsElementExt;

/// The "Change Signature" refactoring of functions and methods.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsChangeSignatureHandler;

impl RsChangeSignatureHandler {
    pub fn target_not_found_message(&self) -> String {
        RsBundle::message(
            "dialog.message.caret.should.be.positioned.at.function.or.method",
            &[],
        )
    }

    /// The function `element` belongs to, or the function called at `element`. Stops at the
    /// enclosing block.
    pub fn find_target_member(
        &self,
        db: &RoverDb,
        element: &SyntaxToken,
    ) -> Option<PsiNode<RsFunction>> {
        for node in element.parent_ancestors() {
            if let Some(function) = RsFunction::cast(node.clone()) {
                return Some(PsiNode::new(function));
            }
            if let Some(call) = RsCallExpr::cast(node.clone()) {
                let Some(RsExpr::PathExpr(callee)) = call.expr() else {
                    return None;
                };
                let resolved = PsiNode::new(callee.path()?).reference(db)?.resolve(db)?;
                return resolved.cast::<PsiNode<RsFunction>>();
            }
            if let Some(call) = RsMethodCall::cast(node.clone()) {
                let resolved = PsiNode::new(call).reference(db)?.resolve(db)?;
                return resolved.cast::<PsiNode<RsFunction>>();
            }
            if RsBlock::can_cast(node.kind()) {
                return None;
            }
        }
        None
    }

    /// Changes the signature of the single function of `elements`.
    pub fn invoke_on_elements(&self, ctx: &mut RefactoringContext<'_>, elements: &[AnyRsElement]) {
        let [element] = elements else {
            return;
        };
        let Some(function) = element.cast::<PsiNode<RsFunction>>() else {
            return;
        };
        self.invoke_on_function(ctx, &function);
    }

    fn invoke_on_function(&self, ctx: &mut RefactoringContext<'_>, function: &PsiNode<RsFunction>) {
        let target = get_super_method(ctx.db, function).unwrap_or_else(|| function.clone());
        self.show_refactoring_dialog(ctx, &target);
    }

    fn show_refactoring_dialog(
        &self,
        ctx: &mut RefactoringContext<'_>,
        function: &PsiNode<RsFunction>,
    ) {
        let config = RsChangeFunctionSignatureConfig::create(ctx.db, function);
        match RsChangeSignatureHandler::check_function(ctx.db, function) {
            None => show_change_function_signature_dialog(ctx, config),
            Some(error) => show_cannot_refactor_error_hint(ctx.editor, &error),
        }
    }

    pub fn is_change_signature_available(db: &RoverDb, function: &PsiNode<RsFunction>) -> bool {
        RsChangeSignatureHandler::check_function(db, function).is_none()
    }

    /// Why the signature of `function` cannot be changed, if it cannot.
    fn check_function(db: &RoverDb, function: &PsiNode<RsFunction>) -> Option<String> {
        if function.containing_crate(db).origin() != PackageOrigin::Workspace {
            return Some(RsBundle::message(
                "dialog.message.cannot.change.signature.function.in.foreign.crate",
                &[],
            ));
        }
        if function.value_parameters(db) != function.raw_value_parameters(db) {
            return Some(RsBundle::message(
                "refactoring.change.signature.error.cfg.disabled.parameters",
                &[],
            ));
        }
        None
    }
}

impl RefactoringHandler for RsChangeSignatureHandler {
    fn is_available_on_element_in_editor_and_file(
        &self,
        db: &RoverDb,
        element: &SyntaxToken,
        _editor: &Editor,
        _file: &RsFileBase,
    ) -> bool {
        self.find_target_member(db, element).is_some()
    }

    fn invoke(&self, ctx: &mut RefactoringContext<'_>) {
        let db = ctx.db;
        let Some(file) = ctx.file.as_file() else {
            return;
        };
        let root = file.syntax_node(db).syntax().clone();
        let offset = ctx.editor.caret_offset();
        let leaves = [Some(offset), offset.checked_sub(1.into())];
        let function = leaves
            .into_iter()
            .flatten()
            .filter_map(|offset| find_element_at(&root, offset))
            .find_map(|leaf| self.find_target_member(db, &leaf));
        match function {
            Some(function) => self.invoke_on_function(ctx, &function),
            None => ctx.editor.show_error_hint(self.target_not_found_message()),
        }
    }
}

fn show_cannot_refactor_error_hint(editor: &mut Editor, message: &str) {
    editor.show_error_hint(format!("Cannot perform refactoring.\n{message}"));
}

/// Lets the user edit `config` and runs the refactoring with the result.
fn show_change_function_signature_dialog(
    ctx: &mut RefactoringContext<'_>,
    mut config: RsChangeFunctionSignatureConfig,
) {
    let db = ctx.db;
    let Some(input) = ctx.ui.change_signature(change_signature_data(db, &config)) else {
        return;
    };
    if let Err(error) = apply_change_signature_input(db, &mut config, input) {
        ctx.editor.show_error_hint(error);
        return;
    }

    let processor = RsChangeSignatureProcessor::new(config.create_change_info(true));
    let usages = processor.find_usages(db);
    let conflicts =
        RsChangeSignatureUsageProcessor.find_conflicts(db, &processor.change_info, &usages);
    if !ctx.check_conflicts(conflicts) {
        return;
    }
    let result = processor
        .perform_refactoring(db, &mut ctx.transaction, &usages)
        .and_then(|()| ctx.commit());
    if let Err(error) = result {
        tracing::error!("failed to change the signature of a function: {error}");
    }
}

fn change_signature_data(
    db: &RoverDb,
    config: &RsChangeFunctionSignatureConfig,
) -> ChangeSignatureData {
    let visibility = config
        .visibility
        .as_ref()
        .map(|visibility| visibility.text(db))
        .unwrap_or_default();
    let mut visibility_hints = Vec::new();
    for hint in [visibility.as_str(), "", "pub", "pub(crate)", "pub(super)"] {
        if !visibility_hints.iter().any(|it| it == hint) {
            visibility_hints.push(hint.to_owned());
        }
    }
    let return_type = config
        .return_type_display
        .as_ref()
        .map(|type_reference| type_reference.text(db))
        .unwrap_or_default();
    let parameters = config
        .parameters
        .iter()
        .map(|parameter| ChangeSignatureParameter {
            old_index: parameter.index.map(|index| index as u32),
            pattern: parameter.pat_text.clone(),
            ty: parameter.type_.text(db),
            default_value: parameter.default_value.text(db),
        })
        .collect();
    ChangeSignatureData {
        name: config.name.clone(),
        visibility,
        allows_visibility_change: config.allows_visibility_change(db),
        visibility_hints,
        return_type,
        is_async: config.is_async,
        is_unsafe: config.is_unsafe,
        parameters,
        signature_preview: config.signature(db),
    }
}

/// Applies the answer of the user to `config`; the error describes invalid input.
fn apply_change_signature_input(
    db: &RoverDb,
    config: &mut RsChangeFunctionSignatureConfig,
    input: ChangeSignatureInput,
) -> Result<(), String> {
    let factory = RsPsiFactory::new();
    let import_context = AnyRsElement::from(config.function.create_virtual_import_context(db));

    if input.name.trim().is_empty() || !is_valid_rust_variable_identifier(&input.name) {
        return Err(RsBundle::message(
            "dialog.message.function.name.must.be.valid.rust.identifier",
            &[],
        ));
    }
    config.name = input.name;

    let return_type = if input.return_type.trim().is_empty() {
        Some(PsiNode::new(factory.create_type("()")))
    } else {
        type_fragment(&input.return_type, &import_context).type_reference()
    };
    config.return_type_display = Some(return_type.ok_or_else(|| {
        RsBundle::message(
            "dialog.message.function.return.type.must.be.valid.rust.type",
            &[],
        )
    })?);

    if config.allows_visibility_change(db) {
        let visibility = factory.try_create_vis(&input.visibility);
        if visibility.is_none() && !input.visibility.trim().is_empty() {
            return Err(RsBundle::message(
                "dialog.message.function.visibility.must.be.valid.visibility.specifier",
                &[],
            ));
        }
        config.visibility = visibility.map(PsiNode::new);
    }

    config.is_async = input.is_async;
    config.is_unsafe = input.is_unsafe;

    let mut parameters = Vec::with_capacity(input.parameters.len());
    for (position, parameter) in input.parameters.iter().enumerate() {
        let index = parameter.old_index.map(|index| index as usize);
        let existing = match index {
            Some(index) if index < config.original_parameters.len() => config
                .parameters
                .iter()
                .find(|existing| existing.index == Some(index)),
            Some(_) => return Err(invalid_parameter_error(position)),
            None => None,
        };
        let type_ = match existing {
            Some(existing) if existing.type_.text(db) == parameter.ty => existing.type_.clone(),
            _ => {
                let fragment = type_fragment(&parameter.ty, &import_context);
                ParameterProperty::from_text(fragment.type_reference(), &parameter.ty)
            }
        };
        let default_value = match existing {
            Some(existing) if existing.default_value.text(db) == parameter.default_value => {
                existing.default_value.clone()
            }
            _ => {
                let fragment = RsCodeFragment::new_expression(
                    &parameter.default_value,
                    import_context.clone(),
                    Some(import_context.clone()),
                );
                ParameterProperty::from_text(fragment.expr(), &parameter.default_value)
            }
        };
        parameters.push(Parameter::new(
            factory,
            parameter.pattern.clone(),
            type_,
            index,
            default_value,
        ));
    }
    let mut seen = Vec::new();
    for (position, parameter) in parameters.iter().enumerate() {
        if let Some(index) = parameter.index {
            if seen.contains(&index) {
                return Err(invalid_parameter_error(position));
            }
            seen.push(index);
        }
    }

    for (index, parameter) in parameters.iter().enumerate() {
        if !parameter.has_valid_pattern(db) {
            return Err(RsBundle::message(
                "dialog.message.parameter.has.invalid.pattern",
                &[&index],
            ));
        }
        match (&parameter.type_, &parameter.default_value) {
            (ParameterProperty::Empty, _) => {
                return Err(RsBundle::message(
                    "dialog.message.please.enter.type.for.parameter",
                    &[&index],
                ));
            }
            (ParameterProperty::Invalid(_), _) => {
                return Err(RsBundle::message(
                    "dialog.message.type.entered.for.parameter.invalid",
                    &[&index],
                ));
            }
            (_, ParameterProperty::Invalid(_)) => {
                return Err(RsBundle::message(
                    "dialog.message.default.value.entered.for.parameter.invalid",
                    &[&index],
                ));
            }
            _ => {}
        }
    }
    config.parameters = parameters;
    Ok(())
}

fn invalid_parameter_error(index: usize) -> String {
    RsBundle::message("dialog.message.parameter.has.invalid.pattern", &[&index])
}

fn type_fragment(text: &str, import_context: &AnyRsElement) -> RsCodeFragment {
    RsCodeFragment::new_type_reference(text, import_context.clone(), Some(import_context.clone()))
}

/// The trait method `function` implements, if the user chooses to change it instead. The
/// trait method is always chosen: there is no hook asking the user.
fn get_super_method(db: &RoverDb, function: &PsiNode<RsFunction>) -> Option<PsiNode<RsFunction>> {
    let super_method = function.super_item(db)?.psi().cast::<RsFunction>()?;
    function.name(db)?;
    let RsAbstractableOwner::Trait(trait_) = super_method.owner(db) else {
        return None;
    };
    trait_.name(db)?;
    Some(super_method)
}
