//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/InvertIfIntention.kt

use std::fmt;

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{AnyRsElement, PsiNode};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsBlock, RsCondition, RsExpr, RsExprStmt, RsIfExpr};
use rover_syntax::red::{SyntaxElement, SyntaxToken};

use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;

/// Negates the condition of an `if` and swaps its branches. Without an `else` branch, the code
/// following the `if` becomes its new body if either part diverges.
#[derive(Debug, Clone, Copy, Default)]
pub struct InvertIfIntention;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct InvertIfIntentionContext {
    pub if_condition: PsiNode<RsExpr>,
    pub kind: InvertIfIntentionContextKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum InvertIfIntentionContextKind {
    ContextWithElse(ContextWithElse),
    ContextWithoutElse(ContextWithoutElse),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ContextWithElse {
    pub if_expr: PsiNode<RsIfExpr>,
    pub then_block: PsiNode<RsBlock>,
    pub else_block: Option<PsiNode<RsBlock>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ContextWithoutElse {
    pub if_expr: PsiNode<RsIfExpr>,
    /// The `if` expression if it is the tail expression of its block, otherwise its statement.
    pub if_stmt: AnyRsElement,
    pub then_block: PsiNode<RsBlock>,
    pub then_block_stmts: Vec<SyntaxElement>,
    pub block: PsiNode<RsBlock>,
    pub next_stmts: Vec<SyntaxElement>,
}

impl ContextWithoutElse {
    /// The branches can be swapped only if the code after the `if` diverges (explicitly or by
    /// the implicit return or continue at the end of its block) and either the `if` diverges too
    /// or nothing follows it.
    fn can_apply_fix(&self, db: &RoverDb) -> bool {
        todo!()
    }
}

impl RsElementBaseIntentionAction for InvertIfIntention {
    type Ctx = InvertIfIntentionContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.invert.if.condition", &[])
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
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<InvertIfIntentionContext> {
        todo!()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: InvertIfIntentionContext) {
        todo!()
    }
}

impl InvertIfIntention {
    fn create_context_without_else(
        db: &RoverDb,
        if_expr: &PsiNode<RsIfExpr>,
        if_condition: &PsiNode<RsExpr>,
        then_block: &PsiNode<RsBlock>,
    ) -> Option<InvertIfIntentionContext> {
        todo!()
    }

    fn handle_with_else_branch(
        ctx: &mut ActionContext<'_>,
        negated_condition: &RsExpr,
        applicable: &ContextWithElse,
    ) -> Option<PsiNode<RsIfExpr>> {
        todo!()
    }

    fn handle_without_else_branch(
        ctx: &mut ActionContext<'_>,
        negated_condition: &RsExpr,
        if_condition: &PsiNode<RsExpr>,
        applicable: &ContextWithoutElse,
    ) -> PsiNode<RsIfExpr> {
        todo!()
    }

    fn replace_psi(ctx: &mut ActionContext<'_>, applicable: &ContextWithoutElse, result: &IfStmts) {
        todo!()
    }

    /// The condition of `if_expr` unless it contains a `let`.
    fn get_suitable_condition(
        db: &RoverDb,
        if_expr: &PsiNode<RsIfExpr>,
    ) -> Option<PsiNode<RsCondition>> {
        todo!()
    }
}

/// The statements of the then-branch of an `if` without `else` and the statements following it
/// in its block, including whitespace and comments.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct IfStmts {
    pub then_block_stmts: Vec<SyntaxElement>,
    pub next_stmts: Vec<SyntaxElement>,
}

impl fmt::Display for IfStmts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("if (...) {")?;
        for stmt in &self.then_block_stmts {
            write!(f, "{stmt}")?;
        }
        f.write_str("}")?;
        for stmt in &self.next_stmts {
            write!(f, "{stmt}")?;
        }
        Ok(())
    }
}

impl IfStmts {
    fn add_semicolon_to_control_flow_exprs(self, db: &RoverDb, factory: &RsPsiFactory) -> IfStmts {
        todo!()
    }

    fn convert_tail_expr_to_return(
        self,
        db: &RoverDb,
        block: &PsiNode<RsBlock>,
        factory: &RsPsiFactory,
    ) -> IfStmts {
        todo!()
    }

    fn convert_return_to_tail_expr(
        self,
        db: &RoverDb,
        block: &PsiNode<RsBlock>,
        factory: &RsPsiFactory,
    ) -> IfStmts {
        todo!()
    }

    fn add_implicit_return_or_continue(
        self,
        db: &RoverDb,
        block: &PsiNode<RsBlock>,
        factory: &RsPsiFactory,
    ) -> IfStmts {
        todo!()
    }

    fn remove_implicit_return_or_continue(self, db: &RoverDb, block: &PsiNode<RsBlock>) -> IfStmts {
        todo!()
    }

    fn remove_nested_return_or_continue_if_no_next_stmts(
        self,
        db: &RoverDb,
        block: &PsiNode<RsBlock>,
    ) -> IfStmts {
        todo!()
    }

    /// Swaps the leading and trailing whitespace of the two parts so that the formatting stays
    /// in place when the parts are swapped.
    fn swap_spaces(self) -> IfStmts {
        todo!()
    }

    fn swap_branches(self) -> IfStmts {
        IfStmts {
            then_block_stmts: self.next_stmts,
            next_stmts: self.then_block_stmts,
        }
    }

    /// Detached copies of the elements, so that they survive the deletion of the originals.
    fn copy_psi(self) -> IfStmts {
        todo!()
    }
}

/// Puts a semicolon after a trailing `return`, `continue` or `break` in `stmts`.
fn add_semicolon_to_control_flow_expr(
    db: &RoverDb,
    stmts: Vec<SyntaxElement>,
    factory: &RsPsiFactory,
) -> Vec<SyntaxElement> {
    todo!()
}

fn remove_last_return_or_continue(
    db: &RoverDb,
    stmts: Vec<SyntaxElement>,
    block: &PsiNode<RsBlock>,
) -> Vec<SyntaxElement> {
    todo!()
}

fn stmts_diverge(db: &RoverDb, stmts: &[SyntaxElement]) -> bool {
    stmts.iter().any(|stmt| is_diverges(db, stmt))
}

/// Whether `element` is an expression or an expression statement of type `!`.
fn is_diverges(db: &RoverDb, element: &SyntaxElement) -> bool {
    todo!()
}

/// Whether `stmts` contain anything but whitespace and comments.
fn has_stmts(stmts: &[SyntaxElement]) -> bool {
    todo!()
}

fn wrap_in_stmt(db: &RoverDb, expr: &PsiNode<RsExpr>, factory: &RsPsiFactory) -> RsExprStmt {
    todo!()
}

fn delete_continuous_child_range(ctx: &mut ActionContext<'_>, stmts: &[SyntaxElement]) {
    todo!()
}

/// Inserts `elements` after `anchor`, in order.
fn add_all_after(ctx: &mut ActionContext<'_>, elements: &[SyntaxElement], anchor: &SyntaxElement) {
    todo!()
}

fn replace(
    stmts: Vec<SyntaxElement>,
    from: &SyntaxElement,
    to: SyntaxElement,
) -> Vec<SyntaxElement> {
    stmts
        .into_iter()
        .map(|it| if it == *from { to.clone() } else { it })
        .collect()
}
