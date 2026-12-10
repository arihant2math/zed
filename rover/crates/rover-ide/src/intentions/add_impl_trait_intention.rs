//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/AddImplTraitIntention.kt

use rover_base::bundle::RsBundle;
use rover_base::ids::FileId;
use rover_base::text::TextSize;
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{
    AnyRsMethodOrPath, AnyRsStructOrEnumItemElement, RsGenericDeclaration, RsGenericDeclarationExt,
    RsNamedElement, RsReferenceElementBase, RsTraitRefExt,
};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsImplItem, RsPath, RsPathType, RsTraitRef, RsTypeReference};
use rover_syntax::red::SyntaxToken;

use crate::fixes::insert_generic_arguments_if_needed;
use crate::framework::action::ActionContext;
use crate::framework::editor::{Editor, TemplateExpression};
use crate::intentions::RsElementBaseIntentionAction;
use crate::intentions::add_impl_intention::insert_impl;
use crate::refactoring::implement_members::generate_missing_trait_members;
use crate::utils::PsiInsertionPlace;
use crate::utils::template::EditorExtExt;

/// Adds `impl Trait for Type {}` after a struct or an enum, lets the user choose the trait in a
/// template and then generates the missing members of the trait.
#[derive(Debug, Clone, Copy, Default)]
pub struct AddImplTraitIntention;

pub struct AddImplTraitIntentionContext {
    pub type_: AnyRsStructOrEnumItemElement,
    pub type_name: String,
    pub place_for_impl: PsiInsertionPlace,
}

impl RsElementBaseIntentionAction for AddImplTraitIntention {
    type Ctx = AddImplTraitIntentionContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.implement.trait", &[])
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        _editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<AddImplTraitIntentionContext> {
        let struct_ = element.parent_ancestors().find_map(|node| {
            AnyRsStructOrEnumItemElement::from_psi_node(PsiNode::new(RsNode::from(node)))
        })?;
        let type_name = struct_.name(db)?;
        let place_for_impl = PsiInsertionPlace::for_item_in_the_scope_of(db, &struct_)?;
        Some(AddImplTraitIntentionContext {
            type_: struct_,
            type_name: type_name.to_string(),
            place_for_impl,
        })
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: AddImplTraitIntentionContext) {
        let db = ctx.db;
        let type_parameter_list = applicable
            .type_
            .type_parameter_list(db)
            .map(|it| it.syntax_node(db));
        let where_clause = applicable
            .type_
            .where_clause(db)
            .map(|it| it.syntax_node(db));
        let new_impl = RsPsiFactory::new().create_trait_impl_item(
            &applicable.type_name,
            "T",
            type_parameter_list.as_ref(),
            where_clause.as_ref(),
        );

        let Some(inserted_impl) = insert_impl(ctx, &applicable.place_for_impl, new_impl.syntax())
        else {
            return;
        };
        let Some(trait_name) = inserted_impl
            .trait_ref(db)
            .and_then(|trait_ref| trait_ref.path(db))
        else {
            return;
        };

        let Some(editor) = ctx.editor() else {
            return;
        };
        let impl_marker = editor.create_range_marker(inserted_impl.text_range());
        let Some(mut template) = editor.new_template_builder(db, &inserted_impl) else {
            editor.dispose_range_marker(impl_marker);
            return;
        };
        template
            .replace_element_expression(db, &trait_name, TemplateExpression::Complete)
            .with_disabled_daemon_highlighting()
            .with_finish_action(move |db, editor| {
                let impl_range = editor.marker_range(impl_marker);
                editor.dispose_range_marker(impl_marker);
                let Some((impl_, _)) =
                    impl_range.and_then(|range| find_impl(db, editor.file_id(), range.start()))
                else {
                    return;
                };
                let mut ctx = ActionContext::new(db).with_editor(editor);
                Self::after_trait_name_entered(&mut ctx, &impl_);
                commit_pending(&mut ctx);
            });
        template.run_inline(db);
    }
}

impl AddImplTraitIntention {
    /// Completes the impl once the user has chosen its trait: adds the missing generic
    /// arguments of the trait, generates the missing members and lets the user name the
    /// generic arguments. Runs when the template over the trait name finishes.
    fn after_trait_name_entered(ctx: &mut ActionContext<'_>, impl_: &PsiNode<RsImplItem>) {
        let db = ctx.db;
        let Some(file_id) = impl_.file_id() else {
            return;
        };
        let impl_offset = impl_.text_range().start();
        let Some(trait_ref) = impl_.trait_ref(db) else {
            return;
        };
        let Some(trait_) = trait_ref.resolve_to_bound_trait(db) else {
            return;
        };

        let inserted_generic_arguments =
            if trait_.element.required_generic_parameters(db).is_empty() {
                None
            } else {
                let Some(path) = trait_ref.path(db) else {
                    return;
                };
                insert_generic_arguments_if_needed(ctx, &AnyRsMethodOrPath::Path(path))
                    .map(|arguments| type_argument_indices(db, &arguments))
            };
        if commit_pending(ctx).is_none() {
            return;
        }

        let Some((impl_, trait_ref)) = find_impl(db, file_id, impl_offset) else {
            return;
        };
        generate_missing_trait_members(ctx, &impl_, &trait_ref);
        if commit_pending(ctx).is_none() {
            return;
        }

        let Some((impl_, trait_ref)) = find_impl(db, file_id, impl_offset) else {
            return;
        };
        let inserted_generic_arguments = inserted_generic_arguments.map(|indices| {
            let arguments = trait_ref
                .path(db)
                .and_then(|path| path.type_argument_list(db))
                .map(|list| list.type_reference_list(db))
                .unwrap_or_default();
            indices
                .into_iter()
                .filter_map(|index| arguments.get(index))
                .filter_map(|argument| AnyRsElement::from_psi_node(argument.psi()))
                .collect()
        });
        Self::show_generic_arguments_template(ctx, &impl_, inserted_generic_arguments);
    }

    fn show_generic_arguments_template(
        ctx: &mut ActionContext<'_>,
        impl_: &PsiNode<RsImplItem>,
        inserted_generic_arguments: Option<Vec<AnyRsElement>>,
    ) {
        let db = ctx.db;
        let inserted_generic_arguments: Vec<PsiNode<RsPathType>> = inserted_generic_arguments
            .into_iter()
            .flatten()
            .filter_map(|argument| argument.cast::<PsiNode<RsPathType>>())
            .collect();
        if inserted_generic_arguments.is_empty() {
            return;
        }
        let Some(members) = impl_.members(db) else {
            return;
        };
        let paths: Vec<PsiNode<RsPath>> = members
            .descendants_of_type::<PsiNode<RsPath>>(db)
            .into_iter()
            .filter(|path| {
                let path_syntax = path.syntax_node(db);
                let in_type_or_expr = path.parent(db).is_some_and(|parent| {
                    matches!(parent.kind(), SyntaxKind::PATH_TYPE | SyntaxKind::PATH_EXPR)
                });
                in_type_or_expr
                    && path_syntax.coloncolon().is_none()
                    && path_syntax.path().is_none()
                    && path_syntax.type_qual().is_none()
            })
            .collect();

        let Some(editor) = ctx.editor() else {
            return;
        };
        let Some(mut template) = editor.new_template_builder(db, impl_) else {
            return;
        };
        for type_ in &inserted_generic_arguments {
            let usages: Vec<&PsiNode<RsPath>> = type_
                .path(db)
                .and_then(|path| path.reference_name(db))
                .map(|name| {
                    paths
                        .iter()
                        .filter(|path| path.reference_name(db).as_ref() == Some(&name))
                        .collect()
                })
                .unwrap_or_default();
            let variable = template.introduce_variable(db, type_, None);
            for usage in usages {
                variable.replace_element_with_variable(db, &mut template, usage);
            }
        }
        template.with_expressions_highlighting();
        template.with_disabled_daemon_highlighting();
        template.run_inline(db);
    }
}

/// Applies the pending modifications of the transaction and the editor.
fn commit_pending(ctx: &mut ActionContext<'_>) -> Option<()> {
    let has_pending = ctx.transaction.has_pending_edits()
        || ctx
            .editor
            .as_deref()
            .is_some_and(|editor| editor.document().is_modified());
    if has_pending && let Err(error) = ctx.commit() {
        tracing::error!("cannot implement the trait: {error}");
        return None;
    }
    Some(())
}

/// The impl starting at `offset` and its trait reference in the current text of the file.
fn find_impl(
    db: &RoverDb,
    file_id: FileId,
    offset: TextSize,
) -> Option<(PsiNode<RsImplItem>, PsiNode<RsTraitRef>)> {
    let token = db
        .rust_syntax(file_id)?
        .token_at_offset(offset)
        .right_biased()?;
    let impl_ = token
        .parent_ancestors()
        .find_map(RsImplItem::cast)
        .map(PsiNode::new)?;
    let trait_ref = impl_.trait_ref(db)?;
    Some((impl_, trait_ref))
}

/// The positions of the type arguments among the type arguments of their list.
fn type_argument_indices(db: &RoverDb, arguments: &[AnyRsElement]) -> Vec<usize> {
    arguments
        .iter()
        .filter_map(|argument| {
            let argument = argument.syntax(db);
            let list = argument.parent()?;
            list.children()
                .filter(|child| RsTypeReference::can_cast(child.kind()))
                .position(|child| child == argument)
        })
        .collect()
}
