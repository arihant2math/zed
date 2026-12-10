//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/changeSignature/impl.kt

use std::iter;
use std::mem;

use rover_core::import::{ImportCandidate, RsImportHelper};
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode, RsElement};
use rover_core::psi::ext::{
    PsiElementSyntaxElementExt, RsElementExt, RsFunctionExt, RsReferenceElementBase,
    RsUnsafetyOwner, RsVisibilityOwner,
};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsCallExpr, RsExpr, RsFunction, RsMethodCall, RsPat, RsPath, RsTypeReference,
    RsValueArgumentList, RsValueParameter, RsValueParameterList,
};
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::intentions::visibility::find_insertion_anchor;
use crate::refactoring::change_signature::{Parameter, RsChangeFunctionSignatureConfig};
use crate::refactoring::extraxt_expression_utils::ExtraxtExpressionUtilsExt;
use crate::utils::import::import_candidates;

/// A usage of the function whose signature is changed.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsFunctionUsage {
    pub element: AnyRsElement,
    pub kind: RsFunctionUsageKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum RsFunctionUsageKind {
    FunctionCall {
        call: PsiNode<RsCallExpr>,
    },
    MethodCall {
        call: PsiNode<RsMethodCall>,
    },
    Reference {
        path: PsiNode<RsPath>,
    },
    /// An implementation of the changed trait method.
    MethodImplementation {
        overridden_method: PsiNode<RsFunction>,
    },
}

impl RsFunctionUsage {
    pub fn function_call(call: PsiNode<RsCallExpr>) -> RsFunctionUsage {
        RsFunctionUsage {
            element: AnyRsElement::from(call.clone()),
            kind: RsFunctionUsageKind::FunctionCall { call },
        }
    }

    pub fn method_call(call: PsiNode<RsMethodCall>) -> RsFunctionUsage {
        RsFunctionUsage {
            element: AnyRsElement::from(call.clone()),
            kind: RsFunctionUsageKind::MethodCall { call },
        }
    }

    pub fn reference(path: PsiNode<RsPath>) -> RsFunctionUsage {
        RsFunctionUsage {
            element: AnyRsElement::from(path.clone()),
            kind: RsFunctionUsageKind::Reference { path },
        }
    }

    pub fn method_implementation(overridden_method: PsiNode<RsFunction>) -> RsFunctionUsage {
        RsFunctionUsage {
            element: AnyRsElement::from(overridden_method.clone()),
            kind: RsFunctionUsageKind::MethodImplementation { overridden_method },
        }
    }

    pub fn is_call_usage(&self) -> bool {
        matches!(
            self.kind,
            RsFunctionUsageKind::FunctionCall { .. } | RsFunctionUsageKind::MethodCall { .. }
        )
    }
}

pub fn find_function_usages(db: &RoverDb, function: &PsiNode<RsFunction>) -> Vec<RsFunctionUsage> {
    function
        .find_usages(db, None)
        .into_iter()
        .filter_map(|element| {
            if let Some(call) = element.cast::<PsiNode<RsCallExpr>>() {
                Some(RsFunctionUsage::function_call(call))
            } else if let Some(call) = element.cast::<PsiNode<RsMethodCall>>() {
                Some(RsFunctionUsage::method_call(call))
            } else if let Some(path) = element.cast::<PsiNode<RsPath>>() {
                Some(RsFunctionUsage::reference(path))
            } else {
                tracing::error!("unexpected usage of a function: {element:?}");
                None
            }
        })
        .collect()
}

/// Updates `usage` (renames it, reorders and adds call arguments), recording the edits in
/// `editor`, the editor of the file of the usage.
pub fn process_function_usage(
    db: &RoverDb,
    editor: &mut SyntaxEditor,
    config: &RsChangeFunctionSignatureConfig,
    usage: &RsFunctionUsage,
) {
    let function = &config.function;
    let factory = RsPsiFactory::new();
    if config.name_changed() {
        rename_function_usage(db, editor, &factory, usage, config);
    }
    if usage.is_call_usage() && config.parameter_set_or_order_changed() {
        change_arguments(db, editor, &factory, usage, config, function.is_method(db));
    }
}

/// Changes the declaration of `function` according to `config`, recording the edits in
/// `editor`, the editor of the file of `function`. Only renames the usages of the parameters
/// unless `change_signature`.
pub fn process_function(
    db: &RoverDb,
    editor: &mut SyntaxEditor,
    config: &RsChangeFunctionSignatureConfig,
    function: &PsiNode<RsFunction>,
    change_signature: bool,
) {
    let factory = RsPsiFactory::new();

    if let Some(parameters) = function.value_parameter_list(db) {
        rename_parameter_usages(
            db,
            editor,
            &parameters.value_parameter_list(db),
            &config.parameters,
        );
    }

    if !change_signature {
        return;
    }

    if config.name_changed() {
        rename(db, editor, &factory, function, config);
    }
    let mut imports = Vec::new();
    change_visibility(db, editor, function, config);
    change_return_type(db, editor, &factory, function, config, &mut imports);

    change_parameters(db, editor, &factory, function, config, &mut imports);
    change_async(db, editor, &factory, function, config);
    change_unsafe(db, editor, &factory, function, config);

    for ty in &config.additional_types_to_import {
        RsImportHelper::import_type_references_from_ty(
            db,
            function,
            ty,
            true,
            true,
            &mut |candidate| imports.push(candidate.clone()),
        );
    }
    import_candidates(db, editor, &imports, function);
}

fn rename(
    db: &RoverDb,
    editor: &mut SyntaxEditor,
    factory: &RsPsiFactory,
    function: &PsiNode<RsFunction>,
    config: &RsChangeFunctionSignatureConfig,
) {
    if let Some(identifier) = function.syntax_node(db).identifier() {
        editor.replace(identifier, factory.create_identifier(&config.name));
    }
}

fn rename_function_usage(
    db: &RoverDb,
    editor: &mut SyntaxEditor,
    factory: &RsPsiFactory,
    usage: &RsFunctionUsage,
    config: &RsChangeFunctionSignatureConfig,
) {
    let identifier = factory.create_identifier(&config.name);
    match &usage.kind {
        RsFunctionUsageKind::Reference { path } => {
            if let Some(name) = path.reference_name_element(db) {
                editor.replace(name, identifier);
            }
        }
        RsFunctionUsageKind::FunctionCall { call } => {
            let Some(RsExpr::PathExpr(expr)) = call.syntax_node(db).expr() else {
                return;
            };
            let Some(path) = expr.path() else {
                return;
            };
            if let Some(name) = PsiNode::new(path).reference_name_element(db) {
                editor.replace(name, identifier);
            }
        }
        RsFunctionUsageKind::MethodCall { call } => {
            if let Some(name) = call.syntax_node(db).identifier() {
                editor.replace(name, identifier);
            }
        }
        RsFunctionUsageKind::MethodImplementation { .. } => {}
    }
}

pub fn change_visibility(
    db: &RoverDb,
    editor: &mut SyntaxEditor,
    function: &PsiNode<RsFunction>,
    config: &RsChangeFunctionSignatureConfig,
) {
    let old_vis = function.vis(db);
    let new_vis = config.visibility.as_ref();
    if old_vis.as_ref().map(|vis| vis.text(db)) == new_vis.map(|vis| vis.text(db)) {
        return;
    }

    match (old_vis, new_vis) {
        (Some(old), Some(new)) => editor.replace(old.syntax(db), new.syntax(db)),
        (Some(old), None) => delete_with_following_whitespace(editor, old.syntax(db)),
        (None, Some(new)) => {
            if let Some(anchor) = find_insertion_anchor(db, function) {
                let space = RsPsiFactory::new().create_whitespace(" ");
                editor.insert_all_before(anchor, vec![new.syntax(db).into(), space.into()]);
            }
        }
        (None, None) => {}
    }
}

fn change_return_type(
    db: &RoverDb,
    editor: &mut SyntaxEditor,
    factory: &RsPsiFactory,
    function: &PsiNode<RsFunction>,
    config: &RsChangeFunctionSignatureConfig,
    imports: &mut Vec<ImportCandidate>,
) {
    let old_ret = function.ret_type(db);
    let old_type = old_ret.as_ref().and_then(|ret| ret.type_reference(db));
    let new_type = config.return_type_reference();
    if are_types_equal(db, old_type.as_ref(), Some(&new_type)) {
        return;
    }

    let is_unit = config.return_type(db).is_unit();
    let ret = (!is_unit).then(|| factory.create_ret_type(&new_type.text(db)));
    match (old_ret, ret) {
        (Some(old), None) => old.delete_with_previous_whitespace(db, editor),
        (Some(old), Some(ret)) => editor.replace(old.syntax(db), ret.syntax().clone()),
        (None, None) => return,
        (None, Some(ret)) => {
            let Some(parameters) = function.value_parameter_list(db) else {
                return;
            };
            let space = factory.create_whitespace(" ");
            editor.insert_all_after(
                parameters.syntax(db),
                vec![space.into(), ret.syntax().clone().into()],
            );
        }
    }
    if !is_unit && let Some(element) = AnyRsElement::from_psi_node(new_type.upcast()) {
        import_type_references(db, function, &element, imports);
    }
}

fn change_arguments(
    db: &RoverDb,
    editor: &mut SyntaxEditor,
    factory: &RsPsiFactory,
    usage: &RsFunctionUsage,
    config: &RsChangeFunctionSignatureConfig,
    is_method: bool,
) {
    let arguments = match &usage.kind {
        RsFunctionUsageKind::FunctionCall { call } => call.syntax_node(db).value_argument_list(),
        RsFunctionUsageKind::MethodCall { call } => call.syntax_node(db).value_argument_list(),
        _ => {
            tracing::error!("arguments of a usage that is not a call: {usage:?}");
            return;
        }
    };
    let Some(arguments) = arguments else {
        return;
    };

    let context = PsiNode::new(arguments.clone());
    let mut imports = Vec::new();
    for parameter in &config.parameters {
        let Some(default_value) = parameter.default_value.item() else {
            continue;
        };
        if let Some(element) = AnyRsElement::from_psi_node(default_value.upcast()) {
            import_type_references(db, &context, &element, &mut imports);
        }
    }
    import_candidates(db, editor, &imports, &context);

    let arguments_copy = detached_copy(arguments.syntax());
    let Some(arguments_list) = RsValueArgumentList::cast(arguments_copy.clone()) else {
        return;
    };
    let expressions: Vec<SyntaxNode> = arguments_list
        .expr_list()
        .map(|expr| expr.syntax().clone())
        .collect();
    let is_ufcs = is_method && matches!(usage.kind, RsFunctionUsageKind::FunctionCall { .. });
    let (parameter_self, parameters_list) = if is_ufcs {
        match expressions.split_first() {
            Some((first, rest)) => (Some(first), rest),
            None => return,
        }
    } else {
        (None, expressions.as_slice())
    };
    fix_parameters_order(
        db,
        editor,
        factory,
        arguments.syntax(),
        &arguments_copy,
        parameter_self,
        parameters_list,
        config,
        &mut |parameter| parameter.default_value.item()?.try_syntax(db),
    );
}

fn change_parameters(
    db: &RoverDb,
    editor: &mut SyntaxEditor,
    factory: &RsPsiFactory,
    function: &PsiNode<RsFunction>,
    config: &RsChangeFunctionSignatureConfig,
    imports: &mut Vec<ImportCandidate>,
) {
    let Some(parameters) = function.value_parameter_list(db) else {
        return;
    };

    import_parameter_types(db, &config.parameters, function, imports);
    change_parameters_name_and_type(
        db,
        editor,
        &parameters.value_parameter_list(db),
        &config.parameters,
    );
    if !config.parameter_set_or_order_changed() {
        return;
    }

    let parameters_syntax = parameters.syntax(db);
    let copy = detached_copy(&parameters_syntax);
    let Some(copy_list) = RsValueParameterList::cast(copy.clone()) else {
        return;
    };
    let copy_parameters: Vec<PsiNode<RsValueParameter>> =
        copy_list.value_parameter_list().map(PsiNode::new).collect();
    let mut copy_editor = SyntaxEditor::new(copy.clone());
    change_parameters_name_and_type(db, &mut copy_editor, &copy_parameters, &config.parameters);
    let parameters_copy = match copy_editor.finish() {
        Ok(edit) => edit.new_root,
        Err(error) => {
            tracing::error!("invalid syntax edit: {error}");
            return;
        }
    };
    let Some(copy_list) = RsValueParameterList::cast(parameters_copy.clone()) else {
        return;
    };
    let parameter_self = copy_list
        .self_parameter()
        .map(|parameter| parameter.syntax().clone());
    let parameters_list: Vec<SyntaxNode> = copy_list
        .value_parameter_list()
        .map(|parameter| parameter.syntax().clone())
        .collect();
    fix_parameters_order(
        db,
        editor,
        factory,
        &parameters_syntax,
        &parameters_copy,
        parameter_self.as_ref(),
        &parameters_list,
        config,
        &mut |descriptor| {
            let type_reference = descriptor.type_reference().try_syntax_node(db)?;
            factory
                .try_create_value_parameter(
                    &descriptor.pat_text,
                    &type_reference,
                    false,
                    false,
                    None,
                )
                .map(|parameter| parameter.syntax().clone())
        },
    );
}

fn change_parameters_name_and_type(
    db: &RoverDb,
    editor: &mut SyntaxEditor,
    parameters: &[PsiNode<RsValueParameter>],
    descriptors: &[Parameter],
) {
    for descriptor in descriptors {
        let Some(index) = descriptor.index else {
            continue;
        };
        if let Some(psi) = parameters.get(index) {
            change_parameter_name_and_type(db, editor, psi, descriptor);
        }
    }
}

fn change_parameter_name_and_type(
    db: &RoverDb,
    editor: &mut SyntaxEditor,
    psi: &PsiNode<RsValueParameter>,
    descriptor: &Parameter,
) {
    let parameter = psi.syntax_node(db);
    if let Some(pat) = parameter.pat()
        && descriptor.pat_text != pat.syntax().text()
    {
        editor.replace(pat.syntax().clone(), descriptor.pat().syntax().clone());
    }
    if let Some(type_reference) = parameter.type_reference() {
        let new_type = descriptor.type_reference();
        let old_type = PsiNode::new(type_reference.clone());
        if !are_types_equal(db, Some(&new_type), Some(&old_type)) {
            editor.replace(type_reference.syntax().clone(), new_type.syntax(db));
        }
    }
}

fn rename_parameter_usages(
    db: &RoverDb,
    editor: &mut SyntaxEditor,
    parameters: &[PsiNode<RsValueParameter>],
    descriptors: &[Parameter],
) {
    for descriptor in descriptors {
        let Some(index) = descriptor.index else {
            continue;
        };
        let Some(parameter) = parameters.get(index) else {
            continue;
        };
        let Some(pat) = parameter.syntax_node(db).pat() else {
            continue;
        };
        let Some(binding) = PsiNode::new(pat.clone()).find_binding(db) else {
            continue;
        };
        if descriptor.pat_text == pat.syntax().text() {
            continue;
        }
        if !matches!(descriptor.pat(), RsPat::PatIdent(_)) || !matches!(pat, RsPat::PatIdent(_)) {
            continue;
        }
        let tree_id = editor.root().tree_id();
        for reference in binding.search_references(db, None) {
            if reference.element().tree_id() == tree_id {
                reference.handle_element_rename(db, editor, &descriptor.pat_text);
            }
        }
    }
}

/// Rewrites the contents of `parameters` (a `RsValueArgumentList` or a `RsValueParameterList`)
/// to the parameters of `config` in their new order. `parameters_copy` is the list with the
/// names and types of its elements already changed; `parameter_self` and `parameters_list`
/// are its elements.
#[allow(clippy::too_many_arguments)]
fn fix_parameters_order(
    _db: &RoverDb,
    editor: &mut SyntaxEditor,
    factory: &RsPsiFactory,
    parameters: &SyntaxNode,
    parameters_copy: &SyntaxNode,
    parameter_self: Option<&SyntaxNode>,
    parameters_list: &[SyntaxNode],
    config: &RsChangeFunctionSignatureConfig,
    create_new_parameter: &mut dyn FnMut(&Parameter) -> Option<SyntaxNode>,
) {
    if parameters_list.len() != config.original_parameters.len() {
        return;
    }
    let descriptors = &config.parameters;
    if descriptors.iter().any(|descriptor| {
        descriptor
            .index
            .is_some_and(|index| index >= parameters_list.len())
    }) {
        return;
    }

    // remove old parameters
    let (Some(lparen), Some(rparen)) = (
        parameters.first_child_or_token(),
        parameters.last_child_or_token(),
    ) else {
        return;
    };
    if let Some(first) = lparen.next_sibling_or_token()
        && first != rparen
        && let Some(last) = rparen.prev_sibling_or_token()
    {
        editor.delete_all(first..=last);
    }
    if descriptors.is_empty() && parameter_self.is_none() {
        return;
    }

    // collect parameters psi in right order
    let is_multiline = parameters_copy.text().contains('\n');
    let mut groups: Vec<Vec<SyntaxElement>> = parameter_self
        .map(collect_surrounding_white_space_and_comments)
        .into_iter()
        .collect();
    for descriptor in descriptors {
        let group = match descriptor.index {
            None => {
                let newline = is_multiline.then(|| SyntaxElement::from(factory.create_newline()));
                let psi = create_new_parameter(descriptor).map(SyntaxElement::from);
                newline.into_iter().chain(psi).collect()
            }
            Some(index) => collect_surrounding_white_space_and_comments(&parameters_list[index]),
        };
        groups.push(group);
    }

    // add parameters one by one
    let rspace = parameters_copy
        .last_child_or_token()
        .and_then(|last| last.prev_sibling_or_token())
        .filter(is_whitespace);
    let is_single_parameter =
        groups.len() == 1 && descriptors.len() < config.original_parameters.len();
    let has_trailing_comma = parameters_list.last().is_some_and(|last| {
        SyntaxElement::from(last.clone())
            .get_next_non_comment_sibling()
            .is_some_and(|next| next.kind() == SyntaxKind::COMMA.raw())
    });
    let mut is_first_element = true;
    for (index, group) in groups.into_iter().enumerate() {
        if index != 0 {
            editor.insert_before(rparen.clone(), factory.create_comma());
        }
        for element in group {
            if Some(&element) == rspace.as_ref() {
                continue; // will be added after loop
            }
            let is_leading_space = mem::take(&mut is_first_element) && is_whitespace(&element);
            if is_single_parameter && is_leading_space {
                continue;
            }
            editor.insert_before(rparen.clone(), element);
        }
    }

    if !is_single_parameter {
        if has_trailing_comma && is_multiline {
            editor.insert_before(rparen.clone(), factory.create_comma());
        }

        if let Some(rspace) = rspace {
            editor.insert_before(rparen, rspace);
        }
    }
}

/// The element with the whitespace and comments around it up to the neighbouring elements.
fn collect_surrounding_white_space_and_comments(element: &SyntaxNode) -> Vec<SyntaxElement> {
    let element = SyntaxElement::from(element.clone());
    let first = element
        .get_prev_non_comment_sibling()
        .and_then(|previous| previous.next_sibling_or_token())
        .unwrap_or_else(|| element.clone());
    let last = element
        .get_next_non_comment_sibling()
        .or_else(|| element.next_sibling_or_token());
    iter::successors(Some(first), |current| {
        current
            .next_sibling_or_token()
            .filter(|next| Some(next) != last.as_ref())
    })
    .collect()
}

fn import_parameter_types(
    db: &RoverDb,
    descriptors: &[Parameter],
    context: &PsiNode<RsFunction>,
    imports: &mut Vec<ImportCandidate>,
) {
    for descriptor in descriptors {
        if let Some(element) = AnyRsElement::from_psi_node(descriptor.type_reference().upcast()) {
            import_type_references(db, context, &element, imports);
        }
    }
}

fn change_async(
    db: &RoverDb,
    editor: &mut SyntaxEditor,
    factory: &RsPsiFactory,
    function: &PsiNode<RsFunction>,
    config: &RsChangeFunctionSignatureConfig,
) {
    let async_ = function.async_(db);
    if config.is_async {
        if async_.is_none() {
            let anchor = function
                .unsafe_(db)
                .or_else(|| function.syntax_node(db).fn_());
            insert_keyword_before(editor, factory, factory.create_async_keyword(), anchor);
        }
    } else if let Some(async_) = async_ {
        delete_with_following_whitespace(editor, async_);
    }
}

fn change_unsafe(
    db: &RoverDb,
    editor: &mut SyntaxEditor,
    factory: &RsPsiFactory,
    function: &PsiNode<RsFunction>,
    config: &RsChangeFunctionSignatureConfig,
) {
    let unsafe_ = function.unsafe_(db);
    if config.is_unsafe {
        if unsafe_.is_none() {
            let anchor = function.syntax_node(db).fn_();
            insert_keyword_before(editor, factory, factory.create_unsafe_keyword(), anchor);
        }
    } else if let Some(unsafe_) = unsafe_ {
        delete_with_following_whitespace(editor, unsafe_);
    }
}

/// Collects the candidates importing the items `element` refers to in `context`. They are
/// imported together with [`import_candidates`], so that each import sees the previous ones.
fn import_type_references(
    db: &RoverDb,
    context: &impl RsElement,
    element: &AnyRsElement,
    imports: &mut Vec<ImportCandidate>,
) {
    RsImportHelper::import_type_references_from_element(db, context, element, &mut |candidate| {
        imports.push(candidate.clone())
    });
}

fn detached_copy(node: &SyntaxNode) -> SyntaxNode {
    SyntaxNode::new_detached(node.green().clone())
}

fn is_whitespace(element: &SyntaxElement) -> bool {
    element.kind() == SyntaxKind::WHITE_SPACE.raw()
}

fn insert_keyword_before(
    editor: &mut SyntaxEditor,
    factory: &RsPsiFactory,
    keyword: impl Into<SyntaxElement>,
    anchor: Option<impl Into<SyntaxElement>>,
) {
    if let Some(anchor) = anchor {
        editor.insert_all_before(
            anchor,
            vec![keyword.into(), factory.create_whitespace(" ").into()],
        );
    }
}

fn delete_with_following_whitespace(editor: &mut SyntaxEditor, element: impl Into<SyntaxElement>) {
    let element = element.into();
    if let Some(whitespace) = element.next_sibling_or_token().filter(is_whitespace) {
        editor.delete(whitespace);
    }
    editor.delete(element);
}

fn are_types_equal(
    db: &RoverDb,
    t1: Option<&PsiNode<RsTypeReference>>,
    t2: Option<&PsiNode<RsTypeReference>>,
) -> bool {
    let text =
        |t: Option<&PsiNode<RsTypeReference>>| t.map_or_else(|| "()".to_owned(), |t| t.text(db));
    text(t1) == text(t2)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parameters(text: &str) -> Vec<SyntaxNode> {
        RsPsiFactory::new()
            .create_function(text)
            .syntax()
            .descendants()
            .filter_map(RsValueParameter::cast)
            .map(|parameter| parameter.syntax().clone())
            .collect()
    }

    fn surrounding_text(parameter: &SyntaxNode) -> String {
        collect_surrounding_white_space_and_comments(parameter)
            .iter()
            .map(SyntaxElement::text)
            .collect()
    }

    #[test]
    fn surrounding_white_space_and_comments() {
        let [first, second] = parameters("fn f( a: i32, /* c */ b: u8 /* d */ ) {}")
            .try_into()
            .unwrap();
        assert_eq!(surrounding_text(&first), " a: i32");
        assert_eq!(surrounding_text(&second), " /* c */ b: u8 /* d */ ");
    }

    #[test]
    fn surrounding_white_space_of_first_parameter_without_leading_space() {
        let [first, second] = parameters("fn f(a: i32,\n    b: u8,\n) {}")
            .try_into()
            .unwrap();
        assert_eq!(surrounding_text(&first), "a: i32");
        assert_eq!(surrounding_text(&second), "\n    b: u8");
    }
}
