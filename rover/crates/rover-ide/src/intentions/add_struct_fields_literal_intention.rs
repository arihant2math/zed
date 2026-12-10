//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/AddStructFieldsLiteralIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{PsiElement, PsiNode};
use rover_core::psi::ext::PsiElementSyntaxElementExt;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsStructLiteral;
use rover_syntax::red::{SyntaxElement, SyntaxToken};
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::fixes::remove_generic_arguments::apply_and_reformat_changes;
use crate::framework::action::ActionContext;
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;
use crate::utils::PsiModificationUtil;
use crate::utils::struct_fields_expander::add_missing_fields_to_struct_literal;

/// Replaces `..` (and the base struct after it) in a struct literal with the missing fields.
#[derive(Debug, Clone, Copy, Default)]
pub struct AddStructFieldsLiteralIntention;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AddStructFieldsLiteralIntentionContext {
    pub struct_literal: PsiNode<RsStructLiteral>,
}

impl RsElementBaseIntentionAction for AddStructFieldsLiteralIntention {
    type Ctx = AddStructFieldsLiteralIntentionContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.replace.with.actual.fields", &[])
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<AddStructFieldsLiteralIntentionContext> {
        if element.kind() != SyntaxKind::DOTDOT.raw() {
            return None;
        }
        let struct_literal = element.parent()?.parent().and_then(RsStructLiteral::cast)?;
        if !PsiModificationUtil::can_replace(db, &element.clone().into()) {
            return None;
        }
        Some(AddStructFieldsLiteralIntentionContext {
            struct_literal: PsiNode::new(struct_literal),
        })
    }

    fn invoke(
        &self,
        ctx: &mut ActionContext<'_>,
        applicable: AddStructFieldsLiteralIntentionContext,
    ) {
        Self::replace_dots_with_missing_fields(ctx, &applicable.struct_literal, false);
    }
}

impl AddStructFieldsLiteralIntention {
    /// Deletes `..` and the base struct expression following it and commits the change.
    pub(crate) fn remove_dots_and_base_struct(
        ctx: &mut ActionContext<'_>,
        struct_literal: &PsiNode<RsStructLiteral>,
    ) {
        let db = ctx.db;
        let Some(dotdot) = struct_literal
            .syntax_node(db)
            .struct_literal_body()
            .and_then(|body| body.dotdot())
        else {
            return;
        };
        let dotdot = SyntaxElement::from(dotdot);

        let mut editor = SyntaxEditor::new(struct_literal.syntax(db));
        if let Some(base_struct) = dotdot.get_next_non_comment_sibling() {
            editor.delete(base_struct);
        }
        editor.delete(dotdot);
        if let Err(error) = apply_and_reformat_changes(ctx, editor) {
            tracing::error!("cannot remove `..` from a struct literal: {error}");
        }
    }

    /// Removes `..` and the base struct from `struct_literal` and adds the fields missing in it.
    pub(crate) fn replace_dots_with_missing_fields(
        ctx: &mut ActionContext<'_>,
        struct_literal: &PsiNode<RsStructLiteral>,
        recursive: bool,
    ) {
        let db = ctx.db;
        let syntax = struct_literal.syntax(db);
        let (Some(file_id), start) = (syntax.file_id(), syntax.text_range().start()) else {
            return;
        };
        Self::remove_dots_and_base_struct(ctx, struct_literal);

        let Some(token) = db
            .rust_syntax(file_id)
            .and_then(|root| root.token_at_offset(start).right_biased())
        else {
            return;
        };
        let Some(struct_literal) = token.parent_ancestors().find(|node| {
            node.kind() == SyntaxKind::STRUCT_LITERAL.raw() && node.text_range().start() == start
        }) else {
            return;
        };
        let Some(struct_literal) = RsStructLiteral::cast(struct_literal) else {
            return;
        };
        add_missing_fields_to_struct_literal(
            ctx,
            &RsPsiFactory::new(),
            &PsiNode::new(struct_literal),
            recursive,
        );
    }
}
