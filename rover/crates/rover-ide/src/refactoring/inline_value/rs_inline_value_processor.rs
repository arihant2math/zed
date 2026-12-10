//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/inlineValue/RsInlineValueProcessor.kt

use std::sync::Arc;

use rover_base::bundle::RsBundle;
use rover_base::stdext::utils::UtilsStrExt;
use rover_core::psi::element::{PsiElement, PsiNode, RsElement, RsNode};
use rover_core::psi::ext::{RsElementExt, RsReferenceElementBase, RsStructLiteralFieldExt};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::resolve::ref_::RsReference;
use rover_db::RoverDb;
use rover_db::edit::{PsiTransaction, PsiTransactionError};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsStructLiteralField;
use rover_syntax::red::SyntaxElement;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::refactoring::inline_utils::RsInlineUsageViewDescriptor;
use crate::refactoring::inline_value::rs_inline_value_handler::{
    InlineValueContext, InlineValueMode,
};

pub struct RsInlineValueProcessor {
    context: InlineValueContext,
    mode: InlineValueMode,
}

impl RsInlineValueProcessor {
    pub fn new(context: InlineValueContext, mode: InlineValueMode) -> RsInlineValueProcessor {
        RsInlineValueProcessor { context, mode }
    }

    pub fn context(&self) -> &InlineValueContext {
        &self.context
    }

    pub fn mode(&self) -> InlineValueMode {
        self.mode
    }

    pub fn find_usages(&self, db: &RoverDb) -> Vec<Arc<dyn RsReference>> {
        if self.mode == InlineValueMode::InlineThisOnly
            && let Some(reference) = &self.context.reference
        {
            return vec![reference.clone()];
        }

        self.context
            .element
            .search_references(db, None)
            .into_iter()
            .map(Arc::from)
            .collect()
    }

    pub fn perform_refactoring(
        &self,
        db: &RoverDb,
        usages: &[Arc<dyn RsReference>],
        transaction: &mut PsiTransaction,
    ) -> Result<(), PsiTransactionError> {
        let factory = RsPsiFactory::new();
        let expr = &self.context.expr;
        for reference in usages {
            let element = reference.element();
            let mut editor = SyntaxEditor::new(element.syntax(db));
            match element.kind() {
                SyntaxKind::STRUCT_LITERAL_FIELD => {
                    let Some(field) = element.cast::<PsiNode<RsStructLiteralField>>() else {
                        continue;
                    };
                    let field_syntax = field.syntax_node(db);
                    let expr_syntax = SyntaxElement::from(expr.syntax(db));
                    if field.is_shorthand(db) {
                        if let Some(name) = field.reference_name_element(db) {
                            editor.insert_all_after(
                                name,
                                vec![
                                    factory.create_colon().into(),
                                    factory.create_whitespace(" ").into(),
                                    expr_syntax,
                                ],
                            );
                        }
                    } else if field_syntax.expr().is_none()
                        && let Some(colon) = field_syntax.colon()
                    {
                        editor.insert_after(colon, expr_syntax);
                    }
                }
                SyntaxKind::PATH => {
                    let Some(parent) = element.parent(db) else {
                        continue;
                    };
                    if parent.kind() != SyntaxKind::PATH_EXPR {
                        continue;
                    }
                    parent.replace_with_adding_parentheses(db, &mut editor, expr, &factory);
                }
                _ => element.replace_with_adding_parentheses(db, &mut editor, expr, &factory),
            }
            transaction.add_syntax_edit(editor)?;
        }
        if self.mode == InlineValueMode::InlineAllAndRemoveOriginal {
            self.context.delete(db, transaction)?;
        }
        Ok(())
    }

    pub fn get_command_name(&self, db: &RoverDb) -> String {
        RsBundle::message(
            "command.name.inline",
            &[&self.context.type_(), &self.context.name(db).as_str()],
        )
    }

    pub fn create_usage_view_descriptor(&self) -> RsInlineUsageViewDescriptor {
        RsInlineUsageViewDescriptor {
            element: self.context.element.clone().into(),
            header: RsBundle::message(
                "list.item.to.inline",
                &[&self.context.type_().capitalized().as_str()],
            ),
        }
    }
}

pub trait RsInlineValueProcessorExt: RsElement {
    /// Replaces the element either with `expr` or `(expr)`, depending on context.
    fn replace_with_adding_parentheses(
        &self,
        db: &RoverDb,
        editor: &mut SyntaxEditor,
        expr: &impl PsiElement,
        factory: &RsPsiFactory,
    );
}

impl<T: RsElement + ?Sized> RsInlineValueProcessorExt for T {
    fn replace_with_adding_parentheses(
        &self,
        db: &RoverDb,
        editor: &mut SyntaxEditor,
        expr: &impl PsiElement,
        factory: &RsPsiFactory,
    ) {
        let parent = self.parent(db);
        let parent_requires_single_expr = parent.as_ref().is_some_and(requires_single_expr);
        let parent_kind = parent.as_ref().map(|parent| parent.kind());
        let needs_parentheses = match expr.kind() {
            SyntaxKind::BINARY_EXPR => {
                parent_kind == Some(SyntaxKind::BINARY_EXPR) || parent_requires_single_expr
            }
            SyntaxKind::STRUCT_LITERAL => matches!(
                parent_kind,
                Some(
                    SyntaxKind::MATCH_EXPR
                        | SyntaxKind::FOR_EXPR
                        | SyntaxKind::CONDITION
                        | SyntaxKind::LET_EXPR
                )
            ),
            _ => is_block_like_expr(&expr.psi()) && parent_requires_single_expr,
        };
        let new_expr = if needs_parentheses {
            SyntaxElement::from(
                factory
                    .create_expression(&format!("({})", expr.text(db)))
                    .syntax()
                    .clone(),
            )
        } else {
            SyntaxElement::from(expr.syntax(db))
        };
        editor.replace(self.syntax(db), new_expr);
    }
}

fn is_block_like_expr(element: &PsiNode<RsNode>) -> bool {
    matches!(
        element.kind(),
        SyntaxKind::RANGE_EXPR
            | SyntaxKind::LAMBDA_EXPR
            | SyntaxKind::MATCH_EXPR
            | SyntaxKind::BLOCK_EXPR
            | SyntaxKind::LOOP_EXPR
            | SyntaxKind::WHILE_EXPR
    )
}

fn requires_single_expr(element: &PsiNode<RsNode>) -> bool {
    matches!(
        element.kind(),
        SyntaxKind::DOT_EXPR
            | SyntaxKind::TRY_EXPR
            | SyntaxKind::UNARY_EXPR
            | SyntaxKind::CAST_EXPR
            | SyntaxKind::CALL_EXPR
    )
}
