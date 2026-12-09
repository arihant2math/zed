//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/inlineValue/RsInlineValueProcessor.kt

use std::sync::Arc;

use rover_base::bundle::RsBundle;
use rover_base::stdext::utils::UtilsStrExt;
use rover_core::psi::element::{PsiElement, PsiNode, RsElement, RsNode};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::resolve::ref_::RsReference;
use rover_db::RoverDb;
use rover_db::edit::{PsiTransaction, PsiTransactionError};
use rover_syntax::generated::SyntaxKind;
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
        todo!()
    }

    pub fn perform_refactoring(
        &self,
        db: &RoverDb,
        usages: &[Arc<dyn RsReference>],
        transaction: &mut PsiTransaction,
    ) -> Result<(), PsiTransactionError> {
        todo!()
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
        todo!()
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
