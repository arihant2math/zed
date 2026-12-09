//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/generate/getter/GenerateGetterHandler.kt

use rover_core::psi::element::{PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{RsFieldDecl, RsNamedElement};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::resolve::KnownItemsRsElementExt;
use rover_core::types::Substitution;
use rover_core::types::extensions::{ExtensionsRsElementExt, ExtensionsRsTypeReferenceExt};
use rover_core::types::infer::FoldExt;
use rover_core::types::ty::{Ty, TyKind};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsFunction, RsImplItem, RsStructItem};
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::framework::refactoring::RefactoringContext;
use crate::refactoring::generate::{
    BaseGenerateAction, BaseGenerateHandler, GenerateAccessorHandler, StructMember,
};

#[derive(Debug, Clone, Copy, Default)]
pub struct GenerateGetterAction {
    handler: GenerateGetterHandler,
}

impl BaseGenerateAction for GenerateGetterAction {
    fn handler(&self) -> &dyn BaseGenerateHandler {
        &self.handler
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct GenerateGetterHandler;

impl GenerateAccessorHandler for GenerateGetterHandler {
    fn dialog_title(&self) -> &str {
        "Select Fields to Generate Getters"
    }

    fn method_name(&self, member: &StructMember) -> String {
        member.argument_identifier.clone()
    }

    fn generate_accessors(
        &self,
        ctx: &mut RefactoringContext<'_>,
        struct_: &PsiNode<RsStructItem>,
        impl_block: Option<&PsiNode<RsImplItem>>,
        chosen_fields: &[StructMember],
        substitution: &Substitution,
    ) -> Option<Vec<PsiNode<RsFunction>>> {
        let db = ctx.db;
        let struct_name = struct_.name(db)?;
        let psi_factory = RsPsiFactory::new();
        let impl_ =
            self.get_or_create_impl_block(ctx, impl_block, &psi_factory, &struct_name, struct_);

        let accessors: Vec<RsFunction> = chosen_fields
            .iter()
            .filter_map(|member| {
                let field_name = &member.argument_identifier;
                let type_ref = member.field.type_reference(db)?;
                let field_type = type_ref.raw_type(db).substitute(substitution);

                let (borrow, type_str) = get_borrow_and_type(
                    db,
                    &field_type,
                    &member.type_reference_text,
                    &member.field.psi(),
                );
                let fn_signature = format!("pub fn {field_name}(&self) -> {borrow}{type_str}");
                let fn_body = format!("{borrow}self.{field_name}");
                Some(
                    psi_factory
                        .create_trait_method_member(&format!("{fn_signature} {{\n{fn_body}\n}}")),
                )
            })
            .collect();
        if accessors.is_empty() {
            return Some(Vec::new());
        }

        let impl_syntax = impl_.try_syntax(db)?;
        let impl_start = impl_syntax.text_range().start();
        let file_id = impl_.file_id()?;
        let rbrace = impl_.syntax_node(db).members()?.rbrace()?;

        let mut editor = SyntaxEditor::new(impl_syntax);
        let mut elements = Vec::with_capacity(accessors.len() * 2 + 1);
        let after_whitespace = rbrace
            .prev_sibling_or_token()
            .is_some_and(|it| it.kind() == SyntaxKind::WHITE_SPACE.raw());
        if !after_whitespace {
            elements.push(psi_factory.create_newline().into());
        }
        for accessor in &accessors {
            elements.push(accessor.syntax().clone().into());
            elements.push(psi_factory.create_newline().into());
        }
        editor.insert_all_before(rbrace, elements);
        let committed = ctx
            .transaction
            .add_syntax_edit(editor)
            .and_then(|_| ctx.commit());
        if let Err(error) = committed {
            tracing::error!("cannot generate accessors: {error}");
            return None;
        }

        let updated_impl = db
            .rust_syntax(file_id)?
            .descendants()
            .filter_map(RsImplItem::cast)
            .find(|it| it.syntax().text_range().start() == impl_start)?;
        let functions: Vec<RsFunction> = updated_impl
            .members()?
            .syntax()
            .children()
            .filter_map(RsFunction::cast)
            .collect();
        let added = functions.len().checked_sub(accessors.len())?;
        Some(
            functions[added..]
                .iter()
                .cloned()
                .map(PsiNode::new)
                .collect(),
        )
    }
}

fn get_borrow_and_type(
    db: &RoverDb,
    type_: &Ty,
    type_reference_text: &str,
    context: &PsiNode<RsNode>,
) -> (String, String) {
    let by_value = || (String::new(), type_reference_text.to_owned());
    let by_reference = || ("&".to_owned(), type_reference_text.to_owned());
    let lookup = || context.impl_lookup(db);
    match type_.kind() {
        _ if type_.is_primitive() => by_value(),
        TyKind::Adt(adt) => {
            if Some(&adt.item) == adt.item.known_items(db).string(db).as_ref() {
                ("&".to_owned(), "str".to_owned())
            } else if !type_.is_moves_by_default(&lookup()) {
                by_value()
            } else {
                by_reference()
            }
        }
        _ if !type_.is_moves_by_default(&lookup()) => by_value(),
        _ => by_reference(),
    }
}
