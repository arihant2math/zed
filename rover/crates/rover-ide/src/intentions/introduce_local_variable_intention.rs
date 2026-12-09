//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/IntroduceLocalVariableIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{PsiElement, PsiNode};
use rover_core::types::extensions::ExtensionsRsExprExt;
use rover_db::RoverDb;
use rover_db::edit::PsiTransaction;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{
    RsBlock, RsExpr, RsExprStmt, RsLambdaExpr, RsMatchArm, RsMatchExpr, RsRetExpr,
};
use rover_syntax::red::{SyntaxElement, SyntaxToken};

use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::framework::refactoring::{
    RefactoringConflict, RefactoringContext, RefactoringPrepareData, RefactoringUi,
    RefactoringUserInput,
};
use crate::intentions::RsElementBaseIntentionAction;
use crate::refactoring::introduce_variable::extract_expression;
use crate::utils::PsiModificationUtil;

/// Binds the value of an expression statement, a returned expression or the body of a match arm
/// or a closure to a new local variable.
#[derive(Debug, Clone, Copy, Default)]
pub struct IntroduceLocalVariableIntention;

impl RsElementBaseIntentionAction for IntroduceLocalVariableIntention {
    type Ctx = PsiNode<RsExpr>;

    fn text(&self) -> String {
        RsBundle::message("intention.name.introduce.local.variable", &[])
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn attribute_macro_handling_strategy(&self) -> InvokeInside {
        InvokeInside::MacroCall
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        _editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<PsiNode<RsExpr>> {
        let ancestors = std::iter::once(SyntaxElement::Token(element.clone()))
            .chain(element.parent_ancestors().map(SyntaxElement::Node));
        let found = ancestors
            .take_while(|it| {
                let kind = it.kind();
                !RsBlock::can_cast(kind)
                    && !RsMatchExpr::can_cast(kind)
                    && !RsLambdaExpr::can_cast(kind)
            })
            .find(|it| is_value_position(it))?;
        let expr = RsExpr::cast(found.into_node()?)?;

        let expr = PsiNode::new(expr);
        if expr.type_(db).is_unit() {
            return None;
        }
        if !PsiModificationUtil::can_replace(db, &SyntaxElement::Node(expr.syntax(db))) {
            return None;
        }

        Some(expr)
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: PsiNode<RsExpr>) {
        let db = ctx.db;
        let Some(file) = applicable.containing_file(db) else {
            return;
        };
        let Some(editor) = ctx.editor.as_deref_mut() else {
            return;
        };
        let mut no_ui = NoRefactoringUi;
        let ui: &mut dyn RefactoringUi = match ctx.ui.as_deref_mut() {
            Some(ui) => ui,
            None => &mut no_ui,
        };
        let mut refactoring_ctx = RefactoringContext::new(db, editor, file, ui);
        refactoring_ctx.transaction =
            std::mem::replace(&mut ctx.transaction, PsiTransaction::new());
        extract_expression(
            &mut refactoring_ctx,
            &applicable,
            false,
            &RsBundle::message("command.name.introduce.local.variable", &[]),
        );
        ctx.transaction = refactoring_ctx.transaction;
    }
}

/// Whether the value of `element` is used as the returned value, the value of an expression
/// statement or the body of a match arm or a closure.
fn is_value_position(element: &SyntaxElement) -> bool {
    let parent = match element {
        SyntaxElement::Node(node) => node.parent(),
        SyntaxElement::Token(token) => token.parent(),
    };
    let Some(parent) = parent else {
        return false;
    };
    let is_body = |body: Option<RsExpr>| matches!((&body, element), (Some(body), SyntaxElement::Node(node)) if body.syntax() == node);
    RsRetExpr::can_cast(parent.kind())
        || RsExprStmt::can_cast(parent.kind())
        || RsMatchArm::cast(parent.clone()).is_some_and(|arm| is_body(arm.expr()))
        || RsLambdaExpr::cast(parent).is_some_and(|lambda| is_body(lambda.expr()))
}

/// The user interface of an intention invoked without one: every question is cancelled.
struct NoRefactoringUi;

impl RefactoringUi for NoRefactoringUi {
    fn request(&mut self, _data: RefactoringPrepareData) -> Option<RefactoringUserInput> {
        None
    }

    fn confirm_conflicts(&mut self, _conflicts: &[RefactoringConflict]) -> bool {
        false
    }
}
