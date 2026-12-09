//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/FillFunctionArgumentsFix.kt

use rover_base::bundle::RsBundle;
use rover_base::text::{TextRange, TextSize};
use rover_core::psi::element::{PsiElement, PsiNode, RsElement, RsNode};
use rover_core::psi::ext::RsElementExt;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::resolve::KnownItemsRsElementExt;
use rover_core::types::extensions::{ExtensionsPsiElementExt, ExtensionsRsExprExt};
use rover_core::types::ty::{FnSig, Ty, TyKind};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsCallExpr, RsExpr, RsMethodCall, RsValueArgumentList};
use rover_syntax::red::SyntaxElement;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::annotator::rs_error_annotator::RsErrorAnnotatorRsValueArgumentListExt;
use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;
use crate::utils::rs_default_value_builder::RsDefaultValueBuilder;
use crate::utils::template::EditorExtExt;

/// Inserts default values for the missing arguments of a call and lets the user edit them.
#[derive(Debug, Clone)]
pub struct FillFunctionArgumentsFix {
    element: PsiNode<RsNode>,
}

impl FillFunctionArgumentsFix {
    pub fn new(element: PsiNode<RsNode>) -> FillFunctionArgumentsFix {
        FillFunctionArgumentsFix { element }
    }
}

impl RsQuickFixBase for FillFunctionArgumentsFix {
    type Element = PsiNode<RsNode>;

    fn element(&self) -> &PsiNode<RsNode> {
        &self.element
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.fill.missing.arguments", &[])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsNode>) {
        let db = ctx.db;
        let Some(arguments) = element.ancestor_or_self::<PsiNode<RsValueArgumentList>>(db) else {
            return;
        };
        let Some(parent) = arguments.parent(db) else {
            return;
        };
        let Some(file_id) = arguments.syntax(db).file_id() else {
            return;
        };

        let Some(required_parameter_count) = arguments
            .get_function_call_context(db)
            .map(|it| it.expected_parameter_count)
        else {
            return;
        };
        let Some(mut parameters) = get_parameter_types(db, &parent) else {
            return;
        };
        parameters.truncate(required_parameter_count);

        let factory = RsPsiFactory::new();
        let Some(containing_mod) = parent.containing_mod(db) else {
            return;
        };
        let builder =
            RsDefaultValueBuilder::new(db, parent.known_items(db), containing_mod, factory, false);
        let bindings = parent.get_local_variable_visible_bindings(db);

        // We are currently looking for an argument for this parameter
        let mut parameter_index = 0;
        // Index of the last found or inserted argument
        let mut argument_index: isize = -1;

        let mut argument_list: Vec<RsExpr> = Vec::new();
        let mut new_argument_indices: Vec<usize> = Vec::new();
        let children: Vec<SyntaxElement> = arguments.syntax(db).children_with_tokens().collect();
        let mut child_index = 0;

        while parameter_index < parameters.len() {
            let child = children.get(child_index);
            child_index += 1;

            let is_comma = child.is_some_and(is_comma);
            let at_end = child.is_none_or(|it| it.kind() == SyntaxKind::RPAREN.raw());
            if at_end || is_comma {
                // We are either at the end or at a comma.
                // If we are missing an argument for the current parameter, we have to insert it.
                if argument_index < parameter_index as isize {
                    argument_list.push(builder.build_for(&parameters[parameter_index], &bindings));
                    argument_index += 1;
                    new_argument_indices.push(argument_index as usize);
                }
                parameter_index += 1;
            } else if let Some(expr) = child
                .and_then(SyntaxElement::as_node)
                .and_then(|it| RsExpr::cast(it.clone()))
            {
                argument_list.push(expr);
                argument_index += 1;
            }
        }

        let Some(new_argument_list) = factory.try_create_value_argument_list(&argument_list) else {
            return;
        };
        let old_arguments = arguments.syntax(db);
        let range = TextRange::at(
            old_arguments.text_range().start(),
            TextSize::of(new_argument_list.syntax().text().as_str()),
        );
        let mut editor = SyntaxEditor::new(old_arguments.clone());
        editor.replace(old_arguments, new_argument_list.syntax().clone());
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot fill the arguments: {error}");
            return;
        }
        if ctx.editor.is_none() {
            return;
        }
        if let Err(error) = ctx.commit() {
            tracing::error!("cannot fill the arguments: {error}");
            return;
        }

        let Some(inserted_arguments) = db.rust_syntax(file_id).and_then(|root| {
            let element = root.covering_element(range);
            let node = element.as_node().cloned().or_else(|| element.parent())?;
            node.ancestors()
                .take_while(|it| it.text_range() == range)
                .find_map(RsValueArgumentList::cast)
        }) else {
            return;
        };
        let exprs: Vec<RsExpr> = inserted_arguments.expr_list().collect();
        let to_be_changed: Vec<PsiNode<RsExpr>> = new_argument_indices
            .into_iter()
            .filter_map(|index| exprs.get(index).cloned().map(PsiNode::new))
            .collect();
        if let Some(editor) = ctx.editor() {
            editor.build_and_run_template(
                db,
                &PsiNode::new(inserted_arguments),
                to_be_changed,
                None,
            );
        }
    }
}

/// Whether `element` is a comma, or an error element starting with one.
fn is_comma(element: &SyntaxElement) -> bool {
    let comma = SyntaxKind::COMMA.raw();
    element.kind() == comma
        || (element.kind() == SyntaxKind::ERROR.raw()
            && element
                .as_node()
                .and_then(|it| it.first_child_or_token())
                .is_some_and(|it| it.kind() == comma))
}

fn fn_sig(ty: &Ty) -> Option<&FnSig> {
    match ty.kind() {
        TyKind::FunctionDef(it) => Some(&it.fn_sig),
        TyKind::FunctionPointer(it) => Some(&it.fn_sig),
        TyKind::Closure(it) => Some(&it.fn_sig),
        _ => None,
    }
}

/// The parameter types of the function called by `element`, a call or a method call; the
/// `self` parameter of a method is skipped.
fn get_parameter_types(db: &RoverDb, element: &PsiNode<RsNode>) -> Option<Vec<Ty>> {
    if let Some(call) = element.cast::<RsCallExpr>() {
        let ty = call.expr(db)?.type_(db);
        return Some(fn_sig(&ty)?.param_types.clone());
    }
    let call = element.cast::<RsMethodCall>()?;
    let ty = call.inference(db)?.get_resolved_method_type(&call)?;
    Some(fn_sig(&ty)?.param_types.iter().skip(1).cloned().collect())
}
