//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/InvertIfIntention.kt

use std::fmt;

use rover_base::bundle::RsBundle;
use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{
    AnyRsFunctionOrLambda, AnyRsLooplikeExpr, BinaryOperator, BoolOp, RsExprRsBinaryExprExt,
    RsStmtRsExprStmtExt,
};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::types::ExtensionsRsExprExt;
use rover_core::utils::RsBooleanExpUtilsPsiElementExt;
use rover_db::RoverDb;
use rover_db::edit::PsiTransactionError;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsBlock, RsCondition, RsExpr, RsExprStmt, RsIfExpr};
use rover_syntax::red::{Direction, SyntaxElement, SyntaxNode, SyntaxToken};
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::token_type::RS_COMMENTS;

use crate::formatter::settings::RsCodeStyleSettings;
use crate::formatter::{CodeStyleSettings, RsFormattingModelBuilder};
use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::framework::{CommonCodeStyleSettings, format_ranges};
use crate::intentions::RsElementBaseIntentionAction;
use crate::intentions::demorgans_law_intention::{
    DemorgansLawIntention, DemorgansLawIntentionContext,
};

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
        let has_implicit_return_or_continue = block_owner(db, &self.block) != BlockOwner::Other;

        let if_diverges = stmts_diverge(db, &self.then_block_stmts);
        let next_diverges = stmts_diverge(db, &self.next_stmts) || has_implicit_return_or_continue;
        let next_is_empty = !has_stmts(&self.next_stmts);
        next_diverges && (if_diverges || next_is_empty)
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
        _editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<InvertIfIntentionContext> {
        let if_expr = PsiNode::new(element.parent_ancestors().find_map(RsIfExpr::cast)?);
        let syntax = if_expr.syntax_node(db);
        if syntax.if_().as_ref() != Some(element) {
            return None;
        }
        let condition = Self::get_suitable_condition(db, &if_expr)?;
        let condition_expr = PsiNode::new(condition.syntax_node(db).expr()?);
        let then_block = PsiNode::new(syntax.block()?);
        let else_block = syntax
            .else_branch()
            .and_then(|branch| branch.block())
            .map(PsiNode::new);

        if else_block.is_some() {
            Some(InvertIfIntentionContext {
                if_condition: condition_expr,
                kind: InvertIfIntentionContextKind::ContextWithElse(ContextWithElse {
                    if_expr,
                    then_block,
                    else_block,
                }),
            })
        } else {
            Self::create_context_without_else(db, &if_expr, &condition_expr, &then_block)
        }
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: InvertIfIntentionContext) {
        let db = ctx.db;
        let negated_condition = applicable.if_condition.negate(db).clone_subtree();

        let new_if_expr = match &applicable.kind {
            InvertIfIntentionContextKind::ContextWithElse(with_else) => {
                Self::handle_with_else_branch(ctx, &negated_condition, with_else)
            }
            InvertIfIntentionContextKind::ContextWithoutElse(without_else) => {
                Self::handle_without_else_branch(
                    ctx,
                    &negated_condition,
                    &applicable.if_condition,
                    without_else,
                )
            }
        };
        let Some(new_if_expr) = new_if_expr else {
            return;
        };

        let Some(RsExpr::UnaryExpr(new_condition)) = new_if_expr
            .syntax_node(db)
            .condition()
            .and_then(|condition| condition.expr())
        else {
            return;
        };
        if new_condition.excl().is_none() {
            return;
        }
        let Some(RsExpr::BinaryExpr(binary_expr)) = (match new_condition.expr() {
            Some(RsExpr::ParenExpr(paren)) => paren.expr(),
            _ => None,
        }) else {
            return;
        };
        let binary_expr = PsiNode::new(binary_expr);
        let binary_op_type = binary_expr.operator_type(db);
        if !matches!(binary_op_type, BinaryOperator::Bool(BoolOp::Logic(_))) {
            return;
        }
        let demorgan = DemorgansLawIntentionContext {
            binary_expr,
            binary_op_type,
        };
        RsElementBaseIntentionAction::invoke(&DemorgansLawIntention, ctx, demorgan);
    }
}

impl InvertIfIntention {
    fn create_context_without_else(
        db: &RoverDb,
        if_expr: &PsiNode<RsIfExpr>,
        if_condition: &PsiNode<RsExpr>,
        then_block: &PsiNode<RsBlock>,
    ) -> Option<InvertIfIntentionContext> {
        let then_syntax = then_block.syntax_node(db);
        let then_block_stmts = siblings_until(
            then_syntax.lbrace()?.next_sibling_or_token(),
            then_syntax.rbrace().as_ref(),
        );

        let if_syntax = if_expr.syntax(db);
        let parent = if_syntax.parent()?;
        let (if_stmt, block) = if let Some(stmt) = RsExprStmt::cast(parent.clone()) {
            // usual statement
            let block = RsBlock::cast(stmt.syntax().parent()?)?;
            (parent, block)
        } else if let Some(block) = RsBlock::cast(parent) {
            // tail expr
            (if_syntax, block)
        } else {
            return None;
        };
        let next_stmts = siblings_until(if_stmt.next_sibling_or_token(), block.rbrace().as_ref());

        let context = ContextWithoutElse {
            if_expr: if_expr.clone(),
            if_stmt: AnyRsElement::from_psi_node(PsiNode::new(RsNode::from(if_stmt)))?,
            then_block: then_block.clone(),
            then_block_stmts,
            block: PsiNode::new(block),
            next_stmts,
        };
        context.can_apply_fix(db).then(|| InvertIfIntentionContext {
            if_condition: if_condition.clone(),
            kind: InvertIfIntentionContextKind::ContextWithoutElse(context),
        })
    }

    fn handle_with_else_branch(
        ctx: &mut ActionContext<'_>,
        negated_condition: &RsExpr,
        applicable: &ContextWithElse,
    ) -> Option<PsiNode<RsIfExpr>> {
        let db = ctx.db;
        let factory = RsPsiFactory::new();
        let else_block = applicable.else_block.as_ref()?;
        let new_if = factory.create_if_else_expression(
            negated_condition,
            &else_block.syntax_node(db),
            &applicable.then_block.syntax_node(db),
        );
        let if_syntax = applicable.if_expr.syntax(db);
        let if_offset = if_syntax.text_range().start();
        let mut editor = SyntaxEditor::new(if_syntax.root());
        editor.replace(if_syntax, new_if.syntax().clone());
        apply_edit(ctx, editor, applicable.if_expr.file_id()?, if_offset, false)
    }

    fn handle_without_else_branch(
        ctx: &mut ActionContext<'_>,
        negated_condition: &RsExpr,
        if_condition: &PsiNode<RsExpr>,
        applicable: &ContextWithoutElse,
    ) -> Option<PsiNode<RsIfExpr>> {
        let db = ctx.db;
        let factory = RsPsiFactory::new();
        let source = IfStmts {
            then_block_stmts: applicable.then_block_stmts.clone(),
            next_stmts: applicable.next_stmts.clone(),
        };
        let target = source
            .add_semicolon_to_control_flow_exprs(db, &factory)
            .convert_tail_expr_to_return(db, &applicable.block, &factory)
            .add_implicit_return_or_continue(db, &applicable.block, &factory)
            .swap_spaces()
            .swap_branches()
            .remove_implicit_return_or_continue(db, &applicable.block)
            .remove_nested_return_or_continue_if_no_next_stmts(db, &applicable.block)
            .convert_return_to_tail_expr(db, &applicable.block, &factory)
            .copy_psi();

        let if_offset = applicable
            .if_expr
            .syntax_node(db)
            .if_()?
            .text_range()
            .start();
        let mut editor = SyntaxEditor::new(applicable.if_expr.syntax(db).root());
        editor.replace(if_condition.syntax(db), negated_condition.syntax().clone());
        Self::replace_psi(db, &mut editor, applicable, &target);
        apply_edit(ctx, editor, applicable.if_expr.file_id()?, if_offset, true)
    }

    fn replace_psi(
        db: &RoverDb,
        editor: &mut SyntaxEditor,
        applicable: &ContextWithoutElse,
        result: &IfStmts,
    ) {
        delete_continuous_child_range(editor, &applicable.then_block_stmts);
        delete_continuous_child_range(editor, &applicable.next_stmts);

        if let Some(lbrace) = applicable.then_block.syntax_node(db).lbrace() {
            add_all_after(editor, &result.then_block_stmts, &lbrace.into());
        }
        add_all_after(
            editor,
            &result.next_stmts,
            &applicable.if_stmt.syntax(db).into(),
        );
    }

    /// The condition of `if_expr` unless it contains a `let`.
    fn get_suitable_condition(
        db: &RoverDb,
        if_expr: &PsiNode<RsIfExpr>,
    ) -> Option<PsiNode<RsCondition>> {
        let condition = if_expr.syntax_node(db).condition()?;
        let has_let = condition.expr().is_some_and(|expr| {
            expr.syntax()
                .descendants()
                .any(|node| node.kind() == SyntaxKind::LET_EXPR.raw())
        });
        (!has_let).then(|| PsiNode::new(condition))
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
    /// `{ return 1 }` => `{ return 1; }`
    /// `{ break }` => `{ break; }`
    /// `{ continue }` => `{ continue; }`
    fn add_semicolon_to_control_flow_exprs(self, db: &RoverDb, factory: &RsPsiFactory) -> IfStmts {
        IfStmts {
            then_block_stmts: add_semicolon_to_control_flow_expr(
                db,
                self.then_block_stmts,
                factory,
            ),
            next_stmts: add_semicolon_to_control_flow_expr(db, self.next_stmts, factory),
        }
    }

    /// `fn foo() { 1 }` => `fn foo() { return 1; }`
    fn convert_tail_expr_to_return(
        self,
        db: &RoverDb,
        block: &PsiNode<RsBlock>,
        factory: &RsPsiFactory,
    ) -> IfStmts {
        if block_owner(db, block) != BlockOwner::FunctionOrLambda {
            return self;
        }
        let Some(tail_stmt) = self
            .next_stmts
            .iter()
            .rev()
            .filter_map(as_expr_stmt)
            .find(|stmt| PsiNode::new(stmt.clone()).is_tail_stmt(db))
        else {
            return self;
        };
        let Some(expr) = tail_stmt.expr() else {
            return self;
        };
        if PsiNode::new(expr).type_(db).is_unit() {
            return self;
        }

        let ret_stmt = factory.create_statement(&format!("return {};", tail_stmt.syntax().text()));
        IfStmts {
            next_stmts: replace(
                self.next_stmts,
                &tail_stmt.syntax().clone().into(),
                ret_stmt.syntax().clone().into(),
            ),
            ..self
        }
    }

    fn convert_return_to_tail_expr(
        self,
        db: &RoverDb,
        block: &PsiNode<RsBlock>,
        factory: &RsPsiFactory,
    ) -> IfStmts {
        if block_owner(db, block) != BlockOwner::FunctionOrLambda {
            return self;
        }
        let Some(last_stmt) = last_expr_stmt(&self.next_stmts) else {
            return self;
        };
        let Some(RsExpr::RetExpr(last_expr)) = last_stmt.expr() else {
            return self;
        };
        let Some(expr) = last_expr.expr() else {
            return self;
        };
        let Some(tail_stmt) = factory.try_create_expr_stmt_without_semicolon(&expr.syntax().text())
        else {
            return self;
        };
        IfStmts {
            next_stmts: replace(
                self.next_stmts,
                &last_stmt.syntax().clone().into(),
                tail_stmt.syntax().clone().into(),
            ),
            ..self
        }
    }

    /// `fn foo() { ...; }` => `fn foo() { ...; return; }`
    /// `loop { ...; }` => `loop { ...; continue; }`
    fn add_implicit_return_or_continue(
        self,
        db: &RoverDb,
        block: &PsiNode<RsBlock>,
        factory: &RsPsiFactory,
    ) -> IfStmts {
        let last_expr = last_expr_stmt(&self.next_stmts).and_then(|stmt| stmt.expr());
        if last_expr
            .as_ref()
            .is_some_and(|expr| is_diverges(db, &expr.syntax().clone().into()))
        {
            return self;
        }
        let added_stmt = match block_owner(db, block) {
            BlockOwner::FunctionOrLambda => factory.create_statement("return;"),
            BlockOwner::Looplike => factory.create_statement("continue;"),
            BlockOwner::Other => return self,
        };
        let mut next_stmts = self.next_stmts;
        next_stmts.push(added_stmt.syntax().clone().into());
        if last_expr.is_some() {
            next_stmts.push(factory.create_newline().into());
        }
        IfStmts { next_stmts, ..self }
    }

    fn remove_implicit_return_or_continue(self, db: &RoverDb, block: &PsiNode<RsBlock>) -> IfStmts {
        let has_expr = self.next_stmts.iter().any(|stmt| {
            stmt.as_node()
                .is_some_and(|node| RsExpr::can_cast(node.kind()))
        });
        if has_expr {
            return self;
        }
        IfStmts {
            next_stmts: remove_last_return_or_continue(db, self.next_stmts, block),
            ..self
        }
    }

    /// ```text
    /// fn foo() {
    ///     if f {
    ///         ...;
    ///         return;  // removes this unneeded `return`
    ///     }
    /// }
    /// ```
    fn remove_nested_return_or_continue_if_no_next_stmts(
        self,
        db: &RoverDb,
        block: &PsiNode<RsBlock>,
    ) -> IfStmts {
        if has_stmts(&self.next_stmts) {
            return self;
        }
        IfStmts {
            then_block_stmts: remove_last_return_or_continue(db, self.then_block_stmts, block),
            ..self
        }
    }

    /// Swaps the leading and trailing whitespace of the two parts so that the formatting stays
    /// in place when the parts are swapped.
    fn swap_spaces(self) -> IfStmts {
        let (then_stmts, next_stmts) = (&self.then_block_stmts, &self.next_stmts);
        if then_stmts.len() < 3 || next_stmts.len() < 3 {
            return self;
        }
        let (if_first, if_last) = (&then_stmts[0], &then_stmts[then_stmts.len() - 1]);
        let (next_first, next_last) = (&next_stmts[0], &next_stmts[next_stmts.len() - 1]);
        if ![if_first, if_last, next_first, next_last]
            .into_iter()
            .all(is_whitespace)
        {
            return self;
        }
        let swapped = |first: &SyntaxElement, stmts: &[SyntaxElement], last: &SyntaxElement| {
            let mut result = vec![first.clone()];
            result.extend_from_slice(&stmts[1..stmts.len() - 1]);
            result.push(last.clone());
            result
        };
        IfStmts {
            then_block_stmts: swapped(next_first, then_stmts, next_last),
            next_stmts: swapped(if_first, next_stmts, if_last),
        }
    }

    fn swap_branches(self) -> IfStmts {
        IfStmts {
            then_block_stmts: self.next_stmts,
            next_stmts: self.then_block_stmts,
        }
    }

    /// Detached copies of the elements, so that they survive the deletion of the originals.
    fn copy_psi(self) -> IfStmts {
        fn copy(stmts: Vec<SyntaxElement>) -> Vec<SyntaxElement> {
            stmts
                .into_iter()
                .map(|stmt| match stmt {
                    SyntaxElement::Node(node) => {
                        SyntaxNode::new_detached(node.green().clone()).into()
                    }
                    token => token,
                })
                .collect()
        }
        IfStmts {
            then_block_stmts: copy(self.then_block_stmts),
            next_stmts: copy(self.next_stmts),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BlockOwner {
    FunctionOrLambda,
    Looplike,
    Other,
}

fn block_owner(db: &RoverDb, block: &PsiNode<RsBlock>) -> BlockOwner {
    match block.syntax(db).parent().map(|parent| parent.kind()) {
        Some(kind) if AnyRsFunctionOrLambda::can_cast(kind) => BlockOwner::FunctionOrLambda,
        Some(kind) if AnyRsLooplikeExpr::can_cast(kind) => BlockOwner::Looplike,
        _ => BlockOwner::Other,
    }
}

/// Parses the elements from `first` up to `end` (exclusive) among its siblings.
fn siblings_until(first: Option<SyntaxElement>, end: Option<&SyntaxToken>) -> Vec<SyntaxElement> {
    let end = end.map(|end| SyntaxElement::from(end.clone()));
    first
        .into_iter()
        .flat_map(|first| first.siblings_with_tokens(Direction::Next))
        .take_while(|element| Some(element) != end.as_ref())
        .collect()
}

fn as_expr_stmt(element: &SyntaxElement) -> Option<RsExprStmt> {
    RsExprStmt::cast(element.as_node()?.clone())
}

fn last_expr_stmt(stmts: &[SyntaxElement]) -> Option<RsExprStmt> {
    stmts.iter().rev().find_map(as_expr_stmt)
}

/// Commits the edit, reformats the code it changed and finds the `if` expression whose `if`
/// keyword is at `if_offset` in the edited file. The changed code is the `if` expression, and
/// with `to_block_end` also the code following it in the block.
fn apply_edit(
    ctx: &mut ActionContext<'_>,
    editor: SyntaxEditor,
    file_id: FileId,
    if_offset: TextSize,
    to_block_end: bool,
) -> Option<PsiNode<RsIfExpr>> {
    let db = ctx.db;
    if let Err(error) = ctx.add_syntax_edit(editor).and_then(|()| ctx.commit()) {
        tracing::error!("cannot invert `if`: {error}");
        return None;
    }
    let if_expr = find_if_expr(db, file_id, if_offset)?;
    let range = changed_range(&if_expr.syntax_node(db), to_block_end);
    if let Err(error) = reformat(ctx, file_id, range) {
        tracing::error!("cannot reformat the inverted `if`: {error}");
    }
    find_if_expr(db, file_id, if_offset)
}

fn find_if_expr(db: &RoverDb, file_id: FileId, if_offset: TextSize) -> Option<PsiNode<RsIfExpr>> {
    let root = db.rust_syntax(file_id)?;
    let token = root.token_at_offset(if_offset).right_biased()?;
    let if_expr = RsIfExpr::cast(token.parent()?)?;
    (if_expr.if_()? == token).then(|| PsiNode::new(if_expr))
}

fn changed_range(if_expr: &RsIfExpr, to_block_end: bool) -> TextRange {
    let range = if_expr.syntax().text_range();
    if !to_block_end {
        return range;
    }
    let if_stmt = match if_expr.syntax().parent() {
        Some(parent) if parent.kind() == SyntaxKind::EXPR_STMT.raw() => parent,
        _ => if_expr.syntax().clone(),
    };
    match if_stmt
        .parent()
        .and_then(RsBlock::cast)
        .and_then(|block| block.rbrace())
    {
        Some(rbrace) => TextRange::new(if_stmt.text_range().start(), rbrace.text_range().end()),
        None => range,
    }
}

fn reformat(
    ctx: &mut ActionContext<'_>,
    file_id: FileId,
    range: TextRange,
) -> Result<(), PsiTransactionError> {
    let db = ctx.db;
    let (Some(root), Some(text)) = (db.rust_syntax(file_id), db.file_text(file_id)) else {
        return Ok(());
    };
    let settings = CodeStyleSettings::new(
        CommonCodeStyleSettings::default(),
        RsCodeStyleSettings::default(),
    );
    let model = RsFormattingModelBuilder.create_model(&root, &settings);
    let edit = format_ranges(&*model, &text, &[range], settings.common_settings());
    ctx.transaction.add_file_edit(file_id, edit)?;
    ctx.commit()
}

/// Puts a semicolon after a trailing `return`, `continue` or `break` in `stmts`.
fn add_semicolon_to_control_flow_expr(
    db: &RoverDb,
    stmts: Vec<SyntaxElement>,
    factory: &RsPsiFactory,
) -> Vec<SyntaxElement> {
    let Some(tail_stmt) =
        last_expr_stmt(&stmts).filter(|stmt| PsiNode::new(stmt.clone()).is_tail_stmt(db))
    else {
        return stmts;
    };
    let Some(expr) = tail_stmt.expr() else {
        return stmts;
    };
    if !matches!(
        expr,
        RsExpr::RetExpr(_) | RsExpr::ContExpr(_) | RsExpr::BreakExpr(_)
    ) {
        return stmts;
    }
    match wrap_in_stmt(db, &PsiNode::new(expr), factory) {
        Some(stmt) => replace(
            stmts,
            &tail_stmt.syntax().clone().into(),
            stmt.syntax().clone().into(),
        ),
        None => stmts,
    }
}

fn remove_last_return_or_continue(
    db: &RoverDb,
    stmts: Vec<SyntaxElement>,
    block: &PsiNode<RsBlock>,
) -> Vec<SyntaxElement> {
    let Some(last_stmt) = last_expr_stmt(&stmts) else {
        return stmts;
    };
    let last_expr = last_stmt.expr();
    let can_remove = match block_owner(db, block) {
        BlockOwner::FunctionOrLambda => {
            matches!(&last_expr, Some(RsExpr::RetExpr(ret)) if ret.expr().is_none())
        }
        BlockOwner::Looplike => match &last_expr {
            Some(RsExpr::ContExpr(cont)) => cont.label().is_none(),
            Some(RsExpr::BreakExpr(break_expr)) => break_expr.label().is_none(),
            _ => false,
        },
        BlockOwner::Other => false,
    };
    if can_remove {
        let last_stmt = SyntaxElement::from(last_stmt.syntax().clone());
        stmts
            .into_iter()
            .filter(|stmt| *stmt != last_stmt)
            .collect()
    } else {
        stmts
    }
}

fn stmts_diverge(db: &RoverDb, stmts: &[SyntaxElement]) -> bool {
    stmts.iter().any(|stmt| is_diverges(db, stmt))
}

/// Whether `element` is an expression or an expression statement of type `!`.
fn is_diverges(db: &RoverDb, element: &SyntaxElement) -> bool {
    let Some(node) = element.as_node() else {
        return false;
    };
    let expr = match RsExprStmt::cast(node.clone()) {
        Some(stmt) => stmt.expr(),
        None => RsExpr::cast(node.clone()),
    };
    expr.is_some_and(|expr| PsiNode::new(expr).type_(db).is_never())
}

fn is_whitespace(element: &SyntaxElement) -> bool {
    element.kind() == SyntaxKind::WHITE_SPACE.raw()
}

/// Whether `stmts` contain anything but whitespace and comments.
fn has_stmts(stmts: &[SyntaxElement]) -> bool {
    stmts
        .iter()
        .any(|stmt| !is_whitespace(stmt) && !RS_COMMENTS.contains(stmt.kind()))
}

fn wrap_in_stmt(
    db: &RoverDb,
    expr: &PsiNode<RsExpr>,
    factory: &RsPsiFactory,
) -> Option<RsExprStmt> {
    factory.try_create_expr_stmt_with_semicolon(&expr.text(db))
}

fn delete_continuous_child_range(editor: &mut SyntaxEditor, stmts: &[SyntaxElement]) {
    if let (Some(first), Some(last)) = (stmts.first(), stmts.last()) {
        editor.delete_all(first.clone()..=last.clone());
    }
}

/// Inserts `elements` after `anchor`, in order.
fn add_all_after(editor: &mut SyntaxEditor, elements: &[SyntaxElement], anchor: &SyntaxElement) {
    editor.insert_all_after(anchor.clone(), elements.to_vec());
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
