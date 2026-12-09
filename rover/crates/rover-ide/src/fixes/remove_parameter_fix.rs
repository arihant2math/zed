//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/RemoveParameterFix.kt

use rover_base::bundle::RsBundle;
use rover_base::ids::FileId;
use rover_core::psi::completion_utils::safe_get_original_or_self;
use rover_core::psi::element::{PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{PsiElementExt, RsElementExt, RsFunctionExt, RsPatBindingExt};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{
    RsCallExpr, RsFunction, RsMethodCall, RsPatBinding, RsPatIdent, RsValueParameter,
};
use rover_syntax::syntax_editor::SyntaxEditor;
use rustc_hash::FxHashMap;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Removes a parameter of a function and the corresponding argument of all its calls.
#[derive(Debug, Clone)]
pub struct RemoveParameterFix {
    binding: PsiNode<RsPatBinding>,
    binding_name: String,
}

impl RemoveParameterFix {
    pub fn new(binding: PsiNode<RsPatBinding>, binding_name: String) -> RemoveParameterFix {
        RemoveParameterFix {
            binding,
            binding_name,
        }
    }
}

impl RsQuickFixBase for RemoveParameterFix {
    type Element = PsiNode<RsPatBinding>;

    fn element(&self) -> &PsiNode<RsPatBinding> {
        &self.binding
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.remove.parameter", &[])
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.remove.parameter", &[&self.binding_name])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsPatBinding>) {
        let db = ctx.db;
        let Some(pat_ident) = element.top_level_pattern(db).cast::<RsPatIdent>() else {
            return;
        };
        let Some(parameter) = pat_ident
            .parent(db)
            .and_then(|parent| parent.cast::<RsValueParameter>())
        else {
            return;
        };
        let Some(function) = parameter.ancestor_strict::<PsiNode<RsFunction>>(db) else {
            return;
        };
        let original_function = safe_get_original_or_self(db, &function);
        let calls: Vec<PsiNode<RsNode>> = if function.is_intention_preview_element(db) {
            Vec::new()
        } else {
            let function_calls = original_function.find_function_calls(db, None);
            let method_calls = original_function.find_method_calls(db, None);
            function_calls
                .iter()
                .map(PsiNode::upcast)
                .chain(method_calls.iter().map(PsiNode::upcast))
                .collect()
        };

        let parameter_syntax = parameter.syntax(db);
        let parameter_index = function
            .syntax_node(db)
            .value_parameter_list()
            .and_then(|list| {
                list.value_parameter_list()
                    .position(|it| *it.syntax() == parameter_syntax)
            });
        let Some(parameter_index) = parameter_index else {
            return;
        };

        let mut editor = SyntaxEditor::new(parameter_syntax);
        parameter.delete_with_surrounding_comma_and_whitespace(db, &mut editor);
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot remove parameter: {error}");
            return;
        }
        remove_arguments(ctx, &function, &calls, parameter_index);
    }
}

/// Removes the argument for the parameter `parameter_index` of `function` from `calls`, its
/// calls and method calls. A UFCS call of a method passes `self` as the first argument.
fn remove_arguments(
    ctx: &mut ActionContext<'_>,
    function: &PsiNode<RsFunction>,
    calls: &[PsiNode<RsNode>],
    parameter_index: usize,
) {
    let db = ctx.db;
    let is_method = function.has_self_parameters(db);
    let mut editors: FxHashMap<FileId, SyntaxEditor> = FxHashMap::default();
    for call in calls {
        let call = call.syntax(db);
        let (arguments, is_call_expr) = if let Some(call) = RsCallExpr::cast(call.clone()) {
            (call.value_argument_list(), true)
        } else if let Some(call) = RsMethodCall::cast(call) {
            (call.value_argument_list(), false)
        } else {
            continue;
        };
        let argument_index = if is_method && is_call_expr {
            parameter_index + 1
        } else {
            parameter_index
        };
        let Some(argument) = arguments.and_then(|it| it.expr_list().nth(argument_index)) else {
            continue;
        };
        let Some(file_id) = argument.syntax().file_id() else {
            continue;
        };
        let editor = editors
            .entry(file_id)
            .or_insert_with(|| SyntaxEditor::new(argument.syntax().clone()));
        PsiNode::new(RsNode::from(argument.syntax().clone()))
            .delete_with_surrounding_comma_and_whitespace(db, editor);
    }
    for editor in editors.into_values() {
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot remove argument: {error}");
        }
    }
}
