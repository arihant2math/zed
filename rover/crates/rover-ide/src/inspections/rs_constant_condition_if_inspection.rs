//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsConstantConditionIfInspection.kt

use rover_base::bundle::RsBundle;
use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_core::macros::builtin::contains_cfg_macro_call;
use rover_core::psi::element::{FromPsiNode, PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{
    PsiElementExt, PsiElementSyntaxElementExt, RsBlockExt, RsStmtRsExprStmtExt,
};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::types::extensions::ExtensionsRsExprExt;
use rover_core::utils::evaluation::{ConstExprEvaluatorRsExprExt, PathExprResolver};
use rover_db::RoverDb;
use rover_db::edit::PsiTransactionError;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsBlock, RsBlockExpr, RsCondition, RsElseBranch, RsExprStmt, RsIfExpr, RsLetExpr,
};
use rover_syntax::red::{Direction, SyntaxElement, SyntaxNode};
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::text_edit::TextEdit;

use crate::fixes::substitute_text_fix::SubstituteTextFix;
use crate::formatter::settings::RsCodeStyleSettings;
use crate::formatter::{CodeStyleSettings, RsFormattingModelBuilder};
use crate::framework::action::{ActionContext, LocalQuickFix};
use crate::framework::{CommonCodeStyleSettings, format_ranges};
use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;

/// Detects `if` expressions with a condition that is always `true` or always `false`.
///
/// See also [`RsRedundantElseInspection`](crate::inspections::RsRedundantElseInspection).
#[derive(Debug, Clone, Copy, Default)]
pub struct RsConstantConditionIfInspection;

impl RsConstantConditionIfInspection {
    /// Deletes the `if` expression, together with the `else` of the enclosing `if` when it is
    /// part of an `else if` cascade.
    fn create_delete_else_branch_fix(
        &self,
        db: &RoverDb,
        if_expr: &PsiNode<RsIfExpr>,
        is_inside_cascade_if: bool,
    ) -> Option<Box<dyn LocalQuickFix>> {
        let if_range = if_expr.range_with_prev_space(db);
        let deletion_range = if is_inside_cascade_if {
            let parent_else = if_expr
                .parent(db)
                .and_then(|parent| parent.cast::<RsElseBranch>())?
                .syntax_node(db)
                .else_()?;
            let prev = parent_else.prev_token().map(SyntaxElement::from);
            let else_range = match prev {
                Some(prev) if prev.kind() == SyntaxKind::WHITE_SPACE.raw() => {
                    parent_else.text_range().cover(prev.text_range())
                }
                _ => parent_else.text_range(),
            };
            else_range.cover(if_range)
        } else {
            if_range
        };
        let fix = SubstituteTextFix::delete(
            db,
            RsBundle::message("intention.name.delete.expression", &[]),
            &if_expr.containing_file(db)?,
            deletion_range,
        )?;
        Some(Box::new(fix))
    }
}

impl RsLocalInspectionTool for RsConstantConditionIfInspection {
    fn short_name(&self) -> &'static str {
        "RsConstantConditionIf"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.constant.condition.if.display.name", &[])
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        Visitor {
            inspection: self,
            holder,
        }
        .visit(db, element);
    }
}

struct Visitor<'a, 'h> {
    inspection: &'a RsConstantConditionIfInspection,
    holder: &'a mut RsProblemsHolder<'h>,
}

impl RsWithMacrosInspectionVisitor for Visitor<'_, '_> {
    fn visit_element(&mut self, db: &RoverDb, element: &SyntaxElement) {
        let Some(node) = element.as_node() else {
            return;
        };
        let Some(if_expr) =
            PsiNode::<RsIfExpr>::from_psi_node(PsiNode::new(RsNode::from(node.clone())))
        else {
            return;
        };
        let syntax = if_expr.syntax_node(db);
        let Some(condition) = syntax.condition() else {
            return;
        };
        let Some(condition_expr) = condition.expr() else {
            return;
        };
        if condition_expr
            .syntax()
            .descendants()
            .any(|node| RsLetExpr::can_cast(node.kind()))
        {
            return;
        }
        let condition_expr = PsiNode::new(condition_expr);
        if contains_cfg_macro_call(db, &condition_expr) {
            return;
        }
        let resolver = PathExprResolver::default();
        let Some(condition_value) = condition_expr
            .evaluate(db, &condition_expr.type_(db), Some(&resolver))
            .as_bool()
        else {
            return;
        };

        let is_used_as_expression = is_used_as_expression(db, &if_expr);
        let fix: Option<Box<dyn LocalQuickFix>> =
            if !condition_value && syntax.else_branch().is_none() {
                let is_inside_cascade_if = is_inside_cascade_if(db, &if_expr);
                if is_used_as_expression && !is_inside_cascade_if {
                    return;
                }
                self.inspection
                    .create_delete_else_branch_fix(db, &if_expr, is_inside_cascade_if)
            } else {
                Some(Box::new(SimplifyFix {
                    element: PsiNode::new(condition.clone()),
                    condition_value,
                }))
            };

        self.holder.register_problem(
            db,
            &PsiNode::new(condition),
            RsBundle::message("inspection.message.condition.always", &[&condition_value]),
            fix.into_iter().collect(),
        );
    }
}

/// Replaces the `if` expression with the branch selected by the constant condition.
struct SimplifyFix {
    element: PsiNode<RsCondition>,
    condition_value: bool,
}

impl LocalQuickFix for SimplifyFix {
    fn name(&self) -> String {
        RsBundle::message("intention.name.simplify.expression", &[])
    }

    fn family_name(&self) -> String {
        self.name()
    }

    fn apply(&self, ctx: &mut ActionContext<'_>) {
        let db = ctx.db;
        let Some(if_expr) = self.element.ancestor_strict::<PsiNode<RsIfExpr>>(db) else {
            return;
        };
        let Some(if_node) = if_expr.try_syntax_node(db) else {
            return;
        };
        let else_branch = if_node.else_branch();

        // `if false {} else if ... {} else ...`
        if !self.condition_value
            && let Some(else_if_expr) = else_branch.as_ref().and_then(RsElseBranch::if_expr)
        {
            let mut editor = SyntaxEditor::new(if_node.syntax().clone());
            editor.replace(if_node.syntax().clone(), else_if_expr.syntax().clone());
            let range = if_node.syntax().text_range();
            let caret_offset = ctx
                .editor()
                .map(|editor| editor.caret_offset())
                .filter(|&caret| range.start() < caret && caret < range.end())
                .map(|_| range.start());
            apply_edit(ctx, editor, affected_range(if_node.syntax()), caret_offset);
            return;
        }

        let branch = if self.condition_value {
            if_node.block()
        } else {
            else_branch.and_then(|it| it.block())
        };
        let Some(branch) = branch else {
            return;
        };
        let mut editor = SyntaxEditor::new(if_node.syntax().clone());
        replace_with_block_content(db, &mut editor, &if_expr, &PsiNode::new(branch));
        let replaced_node = match if_node.syntax().parent() {
            Some(parent) if parent.kind() == SyntaxKind::EXPR_STMT.raw() => parent,
            _ => if_node.syntax().clone(),
        };
        // Spliced statements are added after the `if` statement before it is deleted, which
        // leaves the caret at their start as well
        let caret_offset = Some(if_node.syntax().text_range().start());
        apply_edit(ctx, editor, affected_range(&replaced_node), caret_offset);
    }

    fn supports_macros(&self) -> bool {
        true
    }
}

fn is_used_as_expression(db: &RoverDb, if_expr: &PsiNode<RsIfExpr>) -> bool {
    if_expr
        .parent(db)
        .is_none_or(|parent| parent.kind() != SyntaxKind::EXPR_STMT)
}

/// Replaces `if_expr` with the contents of `branch`. Returns the element replacing the
/// expression, `None` if the expression was a statement whose statements were spliced into
/// the enclosing block.
fn replace_with_block_content(
    db: &RoverDb,
    editor: &mut SyntaxEditor,
    if_expr: &PsiNode<RsIfExpr>,
    branch: &PsiNode<RsBlock>,
) -> Option<SyntaxElement> {
    let if_node = if_expr.try_syntax(db)?;
    let branch_node = branch.try_syntax_node(db)?;
    let first_stmt =
        SyntaxElement::from(branch_node.lbrace()?).get_next_non_whitespace_sibling()?;
    let rbrace = SyntaxElement::from(branch_node.rbrace()?);
    let last_stmt = rbrace.get_prev_non_whitespace_sibling()?;

    if let Some(stmt) = if_expr
        .parent(db)
        .and_then(|parent| parent.cast::<RsExprStmt>())
    {
        let stmt_node = stmt.try_syntax(db)?;
        let tail_stmt = match if_expr.block(db) {
            // fn main() {
            //     if true { 1 } else { 0 }
            //     func();
            // }
            Some(block) if !stmt.is_tail_stmt(db) && block == *branch => block
                .syntax_tail_stmt(db)
                .and_then(|tail_stmt| tail_stmt.try_syntax(db)),
            _ => None,
        };
        let mut statements = Vec::new();
        if first_stmt != rbrace {
            for element in first_stmt.siblings_with_tokens(Direction::Next) {
                let is_last = element == last_stmt;
                statements.push(match (&tail_stmt, &element) {
                    (Some(tail_stmt), SyntaxElement::Node(node)) if node == tail_stmt => {
                        with_semicolon(node)
                    }
                    _ => element,
                });
                if is_last {
                    break;
                }
            }
        }
        editor.replace_with_many(stmt_node, statements);
        return None;
    }

    let replace_with: SyntaxElement = if is_inside_cascade_if(db, if_expr) {
        branch_node.syntax().clone().into()
    } else if let Some(expr) = (first_stmt == last_stmt)
        .then(|| {
            first_stmt
                .as_node()
                .and_then(|node| RsExprStmt::cast(node.clone()))
        })
        .flatten()
        .filter(|stmt| stmt.semicolon().is_none())
        .and_then(|stmt| stmt.expr())
    {
        expr.syntax().clone().into()
    } else {
        wrap_as_block_expr(db, branch, &RsPsiFactory::new())?
            .syntax()
            .clone()
            .into()
    };
    editor.replace(if_node, replace_with.clone());
    Some(replace_with)
}

/// A copy of the statement `stmt` ending with a semicolon.
fn with_semicolon(stmt: &SyntaxNode) -> SyntaxElement {
    let copy = SyntaxNode::new_detached(stmt.green().clone());
    let mut editor = SyntaxEditor::new(copy.clone());
    editor.append_child(&copy, RsPsiFactory::new().create_semicolon());
    match editor.finish() {
        Ok(edit) => edit.new_root.into(),
        Err(error) => {
            tracing::error!("cannot add a semicolon to `{}`: {error}", stmt.text());
            copy.into()
        }
    }
}

/// The range from the end of the previous sibling of `node` that is not whitespace to the start
/// of the next one: the code whose formatting depends on `node`.
fn affected_range(node: &SyntaxNode) -> TextRange {
    let element = SyntaxElement::from(node.clone());
    let start = match element.get_prev_non_whitespace_sibling() {
        Some(prev) => prev.text_range().end(),
        None => node.text_range().start(),
    };
    let end = match element.get_next_non_whitespace_sibling() {
        Some(next) => next.text_range().start(),
        None => node.text_range().end(),
    };
    TextRange::new(start, end)
}

/// Applies the changes of `editor` to the file, reformats the code in `affected`, the range the
/// changes are in, and moves the caret to `caret_offset`, an offset outside of the changes.
fn apply_edit(
    ctx: &mut ActionContext<'_>,
    editor: SyntaxEditor,
    affected: TextRange,
    caret_offset: Option<TextSize>,
) {
    let Some(file_id) = editor.root().file_id() else {
        tracing::error!("cannot simplify the condition: the expression does not belong to a file");
        return;
    };
    let edit = match editor.finish() {
        Ok(edit) => edit.text_edit,
        Err(error) => {
            tracing::error!("cannot simplify the condition: {error}");
            return;
        }
    };
    let new_len = edit.change_total_len(affected.len());
    let result = ctx
        .transaction
        .add_file_edit(file_id, edit)
        .map_err(Into::into)
        .and_then(|()| ctx.commit());
    if let Err(error) = result {
        tracing::error!("cannot simplify the condition: {error}");
        return;
    }

    let mut caret_offset = caret_offset;
    if let Some(len) = new_len.filter(|len| *len > TextSize::new(0)) {
        let range = TextRange::at(affected.start(), len);
        match reformat(ctx, file_id, range) {
            Ok(Some(edit)) => {
                caret_offset =
                    caret_offset.map(|offset| edit.apply_to_offset(offset).unwrap_or(offset));
            }
            Ok(None) => {}
            Err(error) => tracing::error!("cannot reformat the simplified expression: {error}"),
        }
    }
    if let (Some(offset), Some(editor)) = (caret_offset, ctx.editor()) {
        editor.move_caret_to_offset(offset);
    }
}

fn reformat(
    ctx: &mut ActionContext<'_>,
    file_id: FileId,
    range: TextRange,
) -> Result<Option<TextEdit>, PsiTransactionError> {
    let db = ctx.db;
    let Some(root) = db.rust_syntax(file_id) else {
        return Ok(None);
    };
    let settings = CodeStyleSettings::new(
        CommonCodeStyleSettings::default(),
        RsCodeStyleSettings::default(),
    );
    let model = RsFormattingModelBuilder.create_model(&root, &settings);
    let edit = format_ranges(&*model, &root.text(), &[range], settings.common_settings());
    ctx.transaction.add_file_edit(file_id, edit.clone())?;
    ctx.commit()?;
    Ok(Some(edit))
}

/// Whether the `if` expression is the `else if` of another `if` expression.
fn is_inside_cascade_if(db: &RoverDb, if_expr: &PsiNode<RsIfExpr>) -> bool {
    if_expr
        .parent(db)
        .is_some_and(|parent| parent.kind() == SyntaxKind::ELSE_BRANCH)
}

fn wrap_as_block_expr(
    db: &RoverDb,
    block: &PsiNode<RsBlock>,
    factory: &RsPsiFactory,
) -> Option<RsBlockExpr> {
    let block_expr = factory.create_block_expr("");
    let detached = SyntaxNode::new_detached(block_expr.syntax().green().clone());
    let empty_block = RsBlockExpr::cast(detached.clone())?.block()?;
    let mut editor = SyntaxEditor::new(detached);
    editor.replace(empty_block.syntax().clone(), block.try_syntax(db)?);
    match editor.finish() {
        Ok(edit) => RsBlockExpr::cast(edit.new_root),
        Err(error) => {
            tracing::error!("cannot wrap the block into a block expression: {error}");
            None
        }
    }
}
