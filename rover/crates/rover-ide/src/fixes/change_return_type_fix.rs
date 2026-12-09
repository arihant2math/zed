//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/ChangeReturnTypeFix.kt

use std::slice;

use rover_base::bundle::RsBundle;
use rover_cargo::project::workspace::PackageOrigin;
use rover_core::import::rs_import_helper::RsImportHelper;
use rover_core::presentation::type_rendering::TypeRenderingExt;
use rover_core::psi::element::{AnyRsElement, PsiElement, PsiNode};
use rover_core::psi::ext::{
    AnyRsFunctionOrLambda, RsAbstractableExt, RsBlockExt, RsElementExt, RsFunctionExt,
    RsFunctionOrLambda, RsNamedElement,
};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::types::extensions::ExtensionsRsTypeReferenceExt;
use rover_core::types::ty::Ty;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::syntax_editor::SyntaxEditor;
use rustc_hash::FxHashSet;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;
use crate::utils::import::import_utils::import_candidates;

/// Changes the return type of the function or closure a returned expression belongs to into
/// the type of the expression.
#[derive(Debug, Clone)]
pub struct ChangeReturnTypeFix {
    element: AnyRsElement,
    actual_ty: Ty,
    text: String,
}

impl ChangeReturnTypeFix {
    fn new(db: &RoverDb, element: AnyRsElement, actual_ty: Ty) -> ChangeReturnTypeFix {
        let text = ChangeReturnTypeFix::fix_text(db, &element, &actual_ty);
        ChangeReturnTypeFix {
            element,
            actual_ty,
            text,
        }
    }

    /// "Change return type of function 'foo' to `T`", naming the kind of the callable owner.
    fn fix_text(db: &RoverDb, element: &AnyRsElement, actual_ty: &Ty) -> String {
        let callable = ChangeReturnTypeFix::find_callable_owner(db, element);
        let (item, name) = match &callable {
            Some(AnyRsFunctionOrLambda::Function(function)) => {
                let item = if function.owner(db).is_impl_or_trait() {
                    " of method"
                } else {
                    " of function"
                };
                let name = function
                    .name(db)
                    .map(|it| format!(" '{it}'"))
                    .unwrap_or_default();
                (item, name)
            }
            Some(AnyRsFunctionOrLambda::LambdaExpr(_)) => (" of closure", String::new()),
            None => ("", String::new()),
        };
        let use_qualified_name = match &callable {
            Some(callable) => RsImportHelper::get_type_references_info_from_tys(
                db,
                callable,
                slice::from_ref(actual_ty),
                true,
                true,
            )
            .to_qualify
            .into_iter()
            .collect(),
            None => FxHashSet::default(),
        };
        let rendered = actual_ty.render(
            db,
            Some(element),
            usize::MAX,
            "<unknown>",
            "<anonymous>",
            "'<unknown>",
            "<unknown>",
            "{integer}",
            "{float}",
            &use_qualified_name,
            true,
            false,
            true,
            true,
        );
        RsBundle::message(
            "intention.name.change.return.type.to",
            &[&item, &name, &rendered],
        )
    }

    fn find_callable_owner(db: &RoverDb, element: &AnyRsElement) -> Option<AnyRsFunctionOrLambda> {
        element.context_strict(db)
    }

    /// The fix for `element`, of type `actual_ty`, if it is returned (by `return` or as the
    /// tail expression) from a workspace function that does not override a trait function, or
    /// from a closure with an explicit return type.
    pub fn create_if_compatible(
        db: &RoverDb,
        element: &AnyRsElement,
        actual_ty: &Ty,
    ) -> Option<ChangeReturnTypeFix> {
        if element.containing_crate(db).origin() != PackageOrigin::Workspace {
            return None;
        }
        let owner = ChangeReturnTypeFix::find_callable_owner(db, element);
        // TODO: Support overridden items
        if let Some(AnyRsFunctionOrLambda::Function(function)) = &owner
            && function.super_item(db).is_some()
        {
            return None;
        }
        let ret_expr = match &owner {
            Some(AnyRsFunctionOrLambda::Function(function)) => function
                .block(db)
                .and_then(|block| block.expanded_tail_expr(db))
                .map(|expr| expr.node_key()),
            Some(AnyRsFunctionOrLambda::LambdaExpr(lambda)) => {
                if lambda.ret_type(db).is_none() {
                    return None;
                }
                lambda
                    .syntax_node(db)
                    .expr()
                    .map(|expr| PsiNode::new(expr).node_key())
            }
            None => return None,
        };
        let is_ret_expr = element
            .parent(db)
            .is_some_and(|parent| parent.kind() == SyntaxKind::RET_EXPR)
            || ret_expr == Some(element.node_key());
        if !is_ret_expr {
            return None;
        }
        Some(ChangeReturnTypeFix::new(
            db,
            element.clone(),
            actual_ty.clone(),
        ))
    }
}

impl RsQuickFixBase for ChangeReturnTypeFix {
    type Element = AnyRsElement;

    fn element(&self) -> &AnyRsElement {
        &self.element
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.change.return.type", &[])
    }

    fn text(&self) -> String {
        self.text.clone()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &AnyRsElement) {
        let db = ctx.db;
        let Some(owner) = ChangeReturnTypeFix::find_callable_owner(db, element) else {
            return;
        };
        let old_ret_type = owner.ret_type(db);
        let mut editor = SyntaxEditor::new(owner.syntax(db).root());

        if self.actual_ty.is_unit() {
            let Some(old_ret_type) = old_ret_type else {
                return;
            };
            old_ret_type.delete_with_previous_whitespace(db, &mut editor);
            add_edit(ctx, editor);
            return;
        }

        let old_ty = old_ret_type
            .as_ref()
            .and_then(|ret_type| ret_type.type_reference(db))
            .map_or_else(Ty::unknown, |type_reference| type_reference.raw_type(db));
        let use_qualified_name: FxHashSet<_> = RsImportHelper::get_type_references_info_from_tys(
            db,
            &owner,
            &[self.actual_ty.clone(), old_ty],
            true,
            true,
        )
        .to_qualify
        .into_iter()
        .collect();
        let text = self.actual_ty.render_insertion_safe(
            db,
            Some(element),
            usize::MAX,
            &use_qualified_name,
            true,
            true,
            true,
            true,
        );
        let factory = RsPsiFactory::new();
        let ret_type = factory.create_ret_type(&text);
        match old_ret_type {
            Some(old_ret_type) => {
                editor.replace(old_ret_type.syntax(db), ret_type.syntax().clone())
            }
            None => {
                let Some(parameters) = owner.value_parameter_list(db) else {
                    return;
                };
                editor.insert_all_after(
                    parameters.syntax(db),
                    vec![
                        factory.create_whitespace(" ").into(),
                        ret_type.syntax().clone().into(),
                    ],
                );
            }
        }
        let mut candidates = Vec::new();
        RsImportHelper::import_type_references_from_ty(
            db,
            &owner,
            &self.actual_ty,
            true,
            true,
            &mut |candidate| candidates.push(candidate.clone()),
        );
        import_candidates(db, &mut editor, &candidates, &owner);
        add_edit(ctx, editor);
    }
}

fn add_edit(ctx: &mut ActionContext<'_>, editor: SyntaxEditor) {
    if let Err(error) = ctx.add_syntax_edit(editor) {
        tracing::error!("cannot change the return type: {error}");
    }
}
