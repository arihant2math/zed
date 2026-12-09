//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/changeSignature/impl.kt

use rover_core::psi::element::{AnyRsElement, PsiNode};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{
    RsCallExpr, RsFunction, RsMethodCall, RsPath, RsTypeReference, RsValueParameter,
};
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::refactoring::change_signature::{Parameter, RsChangeFunctionSignatureConfig};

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
    todo!()
}

/// Updates `usage` (renames it, reorders and adds call arguments), recording the edits in
/// `editor`, the editor of the file of the usage.
pub fn process_function_usage(
    db: &RoverDb,
    editor: &mut SyntaxEditor,
    config: &RsChangeFunctionSignatureConfig,
    usage: &RsFunctionUsage,
) {
    todo!()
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
    todo!()
}

fn rename(
    db: &RoverDb,
    editor: &mut SyntaxEditor,
    factory: &RsPsiFactory,
    function: &PsiNode<RsFunction>,
    config: &RsChangeFunctionSignatureConfig,
) {
    todo!()
}

fn rename_function_usage(
    db: &RoverDb,
    editor: &mut SyntaxEditor,
    factory: &RsPsiFactory,
    usage: &RsFunctionUsage,
    config: &RsChangeFunctionSignatureConfig,
) {
    todo!()
}

pub fn change_visibility(
    db: &RoverDb,
    editor: &mut SyntaxEditor,
    function: &PsiNode<RsFunction>,
    config: &RsChangeFunctionSignatureConfig,
) {
    todo!()
}

fn change_return_type(
    db: &RoverDb,
    editor: &mut SyntaxEditor,
    factory: &RsPsiFactory,
    function: &PsiNode<RsFunction>,
    config: &RsChangeFunctionSignatureConfig,
) {
    todo!()
}

fn change_arguments(
    db: &RoverDb,
    editor: &mut SyntaxEditor,
    factory: &RsPsiFactory,
    usage: &RsFunctionUsage,
    config: &RsChangeFunctionSignatureConfig,
    is_method: bool,
) {
    todo!()
}

fn change_parameters(
    db: &RoverDb,
    editor: &mut SyntaxEditor,
    factory: &RsPsiFactory,
    function: &PsiNode<RsFunction>,
    config: &RsChangeFunctionSignatureConfig,
) {
    todo!()
}

fn change_parameters_name_and_type(
    db: &RoverDb,
    editor: &mut SyntaxEditor,
    parameters: &[PsiNode<RsValueParameter>],
    descriptors: &[Parameter],
) {
    todo!()
}

fn change_parameter_name_and_type(
    db: &RoverDb,
    editor: &mut SyntaxEditor,
    psi: &PsiNode<RsValueParameter>,
    descriptor: &Parameter,
) {
    todo!()
}

fn rename_parameter_usages(
    db: &RoverDb,
    editor: &mut SyntaxEditor,
    parameters: &[PsiNode<RsValueParameter>],
    descriptors: &[Parameter],
) {
    todo!()
}

/// Rewrites the contents of `parameters` (a `RsValueArgumentList` or a `RsValueParameterList`)
/// to the parameters of `config` in their new order. `parameters_copy` is the list with the
/// names and types of its elements already changed; `parameter_self` and `parameters_list`
/// are its elements.
#[allow(clippy::too_many_arguments)]
fn fix_parameters_order(
    db: &RoverDb,
    editor: &mut SyntaxEditor,
    factory: &RsPsiFactory,
    parameters: &SyntaxNode,
    parameters_copy: &SyntaxNode,
    parameter_self: Option<&SyntaxNode>,
    parameters_list: &[SyntaxNode],
    config: &RsChangeFunctionSignatureConfig,
    create_new_parameter: &mut dyn FnMut(&Parameter) -> Option<SyntaxNode>,
) {
    todo!()
}

/// The element with the whitespace and comments around it up to the neighbouring elements.
fn collect_surrounding_white_space_and_comments(element: &SyntaxNode) -> Vec<SyntaxElement> {
    todo!()
}

fn import_parameter_types(
    db: &RoverDb,
    editor: &mut SyntaxEditor,
    descriptors: &[Parameter],
    context: &PsiNode<RsFunction>,
) {
    todo!()
}

fn change_async(
    db: &RoverDb,
    editor: &mut SyntaxEditor,
    factory: &RsPsiFactory,
    function: &PsiNode<RsFunction>,
    config: &RsChangeFunctionSignatureConfig,
) {
    todo!()
}

fn change_unsafe(
    db: &RoverDb,
    editor: &mut SyntaxEditor,
    factory: &RsPsiFactory,
    function: &PsiNode<RsFunction>,
    config: &RsChangeFunctionSignatureConfig,
) {
    todo!()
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
