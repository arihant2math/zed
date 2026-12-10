//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/introduceVariable/impl.kt

use std::ops::Range;

use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_core::psi::element::{PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{RsElementExt, RsStmtRsExprStmtExt};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_db::edit::PsiTransactionError;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{
    RsBlock, RsExpr, RsExprStmt, RsLambdaExpr, RsLetDecl, RsPatBinding, RsUnaryExpr,
};
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::text_edit::TextEdit;
use smol_str::SmolStr;

use crate::formatter::settings::RsCodeStyleSettings;
use crate::formatter::{CodeStyleSettings, RsFormattingModelBuilder};
use crate::framework::editor::{InlineTemplate, RangeMarker, TemplateExpression, TemplateSegment};
use crate::framework::refactoring::RefactoringContext;
use crate::framework::{CommonCodeStyleSettings, format_ranges};
use crate::refactoring::{
    RsNameSuggestionsRsExprExt, SuggestedNames, find_occurrences, move_editor_to_name_element,
    show_occurrences_chooser,
};
use crate::utils::SearchByOffsetPsiElementExt;

const NEW_VARIABLE: &str = "VARIABLE";
const NEW_VARIABLE_USAGE: &str = "VARIABLE_USAGE";

pub fn extract_expression(
    ctx: &mut RefactoringContext<'_>,
    expr: &PsiNode<RsExpr>,
    postfix_let: bool,
    command_name: &str,
) {
    if expr.try_syntax(ctx.db).is_none() {
        return;
    }
    let occurrences = find_occurrences(ctx.db, expr);
    let Some(occurrences_to_replace) =
        show_occurrences_chooser(ctx.db, &*ctx.editor, &mut *ctx.ui, expr, &occurrences)
    else {
        return;
    };
    ExpressionReplacer::new(ctx, expr.clone()).replace_element_for_all_expr(
        &occurrences_to_replace,
        postfix_let,
        command_name,
    );
}

struct ExpressionReplacer<'a, 'ctx> {
    ctx: &'a mut RefactoringContext<'ctx>,
    psi_factory: RsPsiFactory,
    chosen_expr: PsiNode<RsExpr>,
    suggested_names: SuggestedNames,
}

/// Where the new binding is after the edit.
struct NewBinding {
    /// The offset in the original text of the code that contains the binding: the `let`, or
    /// the block the `let` was moved into.
    start: TextSize,
    /// The length of the text that has to be reformatted from `start` on.
    len: TextSize,
    in_block: bool,
}

impl<'a, 'ctx> ExpressionReplacer<'a, 'ctx> {
    fn new(
        ctx: &'a mut RefactoringContext<'ctx>,
        chosen_expr: PsiNode<RsExpr>,
    ) -> ExpressionReplacer<'a, 'ctx> {
        let suggested_names = chosen_expr.suggested_names(ctx.db);
        ExpressionReplacer {
            ctx,
            psi_factory: RsPsiFactory::new(),
            chosen_expr,
            suggested_names,
        }
    }

    fn replace_element_for_all_expr(
        &mut self,
        exprs: &[PsiNode<RsExpr>],
        postfix_let: bool,
        _command_name: &str,
    ) {
        let db = self.ctx.db;
        let Some(anchor) = find_anchor(self.ctx, exprs, &self.chosen_expr) else {
            return;
        };
        let mut sorted_exprs: Vec<&PsiNode<RsExpr>> = exprs.iter().collect();
        sorted_exprs.sort_by_key(|expr| expr.text_range().start());
        let first_expr = sorted_exprs.first().copied().unwrap_or(&self.chosen_expr);

        // `inlinable_expr_stmt` is the element that should be replaced with the new let binding.
        // This is the statement surrounding the entire expression, either with or without a
        // semicolon. In the latter case we replace the expression with a `let` binding only if
        // the expression isn't returned from a block, or if were explicitly told to replace it
        // via a postfix template.
        let inlinable_expr_stmt = first_expr
            .parent(db)
            .and_then(|parent| parent.cast::<RsExprStmt>())
            .filter(|stmt| {
                stmt.syntax(db) == *anchor.syntax() && (!stmt.is_tail_stmt(db) || postfix_let)
            });

        let let_ = self.create_let(&self.suggested_names.default);
        let name = self
            .psi_factory
            .create_expression(&self.suggested_names.default);
        let mut editor = SyntaxEditor::new(anchor.syntax().clone());

        let new_binding = if let Some(stmt) = inlinable_expr_stmt {
            // `inline let` is a statement, i.e. it returns `()`, so this replacement produces
            // equivalent code only when the replaced expression had a value coerced to `()`,
            // i.e. it is either `expr;`, or an expression with a return type of `()`. The
            // latter case is very unlikely in practice, so we use the `inline let` only in the
            // former one. Using inline let in those cases is a simple optimization of the code
            // structure.
            let old = stmt.syntax(db);
            let binding = NewBinding {
                start: old.text_range().start(),
                len: text_len(&let_.syntax().text()),
                in_block: false,
            };
            editor.replace(old, let_.syntax().clone());
            for expr in sorted_exprs.iter().skip(1) {
                editor.replace(expr.syntax(db), name.syntax().clone());
            }
            binding
        } else {
            let parent_lambda = self
                .chosen_expr
                .ancestor_strict::<PsiNode<RsLambdaExpr>>(db);
            let lambda_may_be_anchor = parent_lambda.as_ref().is_some_and(|lambda| {
                sorted_exprs
                    .iter()
                    .all(|expr| lambda.is_ancestor_of(db, *expr))
            });
            let lambda_block = parent_lambda
                .as_ref()
                .filter(|_| lambda_may_be_anchor)
                .and_then(|lambda| {
                    self.move_into_lambda_block_if_needed(
                        &mut editor,
                        lambda,
                        &sorted_exprs,
                        &let_,
                        &name,
                    )
                });
            match lambda_block {
                Some(binding) => binding,
                None => {
                    let binding = self.introduce_let(&mut editor, &anchor, &let_);
                    for expr in &sorted_exprs {
                        editor.replace(expr.syntax(db), name.syntax().clone());
                    }
                    binding
                }
            }
        };

        let Some(let_binding) = self.apply(editor, &anchor, &new_binding) else {
            return;
        };
        let name_elem =
            move_editor_to_name_element(db, &mut *self.ctx.editor, let_binding.as_ref());
        if let Some(name_elem) = name_elem {
            self.perform_inplace_rename(&name_elem);
        }
    }

    /// Creates a let binding for the found expression.
    fn create_let(&self, name: &str) -> RsLetDecl {
        let parent = self.chosen_expr.parent(self.ctx.db);
        // FIXME: should find which of the extracted expressions are used in an actual mutable
        // context.
        let mutable = parent
            .and_then(|parent| parent.cast::<RsUnaryExpr>())
            .is_some_and(|parent| parent.syntax_node(self.ctx.db).mut_().is_some());
        let expr = self.chosen_expr.syntax_node(self.ctx.db);
        self.psi_factory
            .create_let_declaration(name, Some(&expr), mutable, None)
    }

    /// Inserts `let_` and a line break before `anchor`.
    fn introduce_let(
        &self,
        editor: &mut SyntaxEditor,
        anchor: &RsNode,
        let_: &RsLetDecl,
    ) -> NewBinding {
        let newline = self.psi_factory.create_newline();
        let start = anchor.syntax().text_range().start();
        editor.insert_all_before(
            anchor.syntax().clone(),
            vec![let_.syntax().clone().into(), newline.into()],
        );
        NewBinding {
            start,
            len: text_len(&let_.syntax().text()) + TextSize::new(1),
            in_block: false,
        }
    }

    /// If the body of `lambda` is not a block, replaces the replaced expressions inside the body
    /// with `name`, puts the body into a new block and `let_` before it. Expressions outside of
    /// the body are replaced in place. Returns `None` if there is no body to put into a block.
    fn move_into_lambda_block_if_needed(
        &self,
        editor: &mut SyntaxEditor,
        lambda: &PsiNode<RsLambdaExpr>,
        exprs: &[&PsiNode<RsExpr>],
        let_: &RsLetDecl,
        name: &RsExpr,
    ) -> Option<NewBinding> {
        let db = self.ctx.db;
        let body = lambda.syntax_node(db).expr()?;
        let body_range = body.syntax().text_range();
        let body_replaced = exprs.iter().any(|expr| expr.syntax(db) == *body.syntax());
        if matches!(body, RsExpr::BlockExpr(_)) && !body_replaced {
            return None;
        }

        let name_text = name.syntax().text();
        let mut body_text = body.syntax().text();
        for expr in exprs.iter().rev() {
            let range = expr.text_range();
            if body_range.contains_range(range) {
                let relative: Range<usize> = (range - body_range.start()).into();
                body_text.replace_range(relative, &name_text);
            } else {
                editor.replace(expr.syntax(db), name.syntax().clone());
            }
        }
        let block = self
            .psi_factory
            .create_block_expr(&format!("\n{}\n{body_text}\n", let_.syntax().text()));
        let len = text_len(&block.syntax().text());
        editor.replace(body.syntax().clone(), block.syntax().clone());
        Some(NewBinding {
            start: body_range.start(),
            len,
            in_block: true,
        })
    }

    /// Commits the edit of `editor`, reformats the new code and finds the new `let`.
    fn apply(
        &mut self,
        editor: SyntaxEditor,
        anchor: &RsNode,
        new_binding: &NewBinding,
    ) -> Option<Option<PsiNode<RsLetDecl>>> {
        let Some(file_id) = anchor.syntax().file_id() else {
            tracing::error!("cannot introduce a variable: the edited tree has no file");
            return None;
        };
        let edit = match editor.finish() {
            Ok(edit) => edit.text_edit,
            Err(error) => {
                tracing::error!("cannot introduce a variable: {error}");
                return None;
            }
        };
        if let Err(error) = self.ctx.transaction.add_file_edit(file_id, edit.clone()) {
            tracing::error!("cannot introduce a variable: {error}");
            return None;
        }
        if let Err(error) = self.ctx.commit() {
            tracing::error!("cannot introduce a variable: {error}");
            return None;
        }

        let start = edit.apply_to_offset(new_binding.start)?;
        let range = TextRange::at(start, new_binding.len);
        let start = match self.reformat(file_id, range) {
            Ok(format_edit) => format_edit.apply_to_offset(start)?,
            Err(error) => {
                tracing::error!("cannot reformat the new variable: {error}");
                start
            }
        };
        Some(find_let(self.ctx.db, file_id, start, new_binding.in_block))
    }

    fn reformat(
        &mut self,
        file_id: FileId,
        range: TextRange,
    ) -> Result<TextEdit, PsiTransactionError> {
        let db = self.ctx.db;
        let (Some(root), Some(text)) = (db.rust_syntax(file_id), db.file_text(file_id)) else {
            return Ok(TextEdit::default());
        };
        let settings = CodeStyleSettings::new(
            CommonCodeStyleSettings::default(),
            RsCodeStyleSettings::default(),
        );
        let model = RsFormattingModelBuilder.create_model(&root, &settings);
        let edit = format_ranges(&*model, &text, &[range], settings.common_settings());
        self.ctx.transaction.add_file_edit(file_id, edit.clone())?;
        self.ctx.commit()?;
        Ok(edit)
    }

    /// Lets the user rename the new variable together with its usages.
    fn perform_inplace_rename(&mut self, binding: &PsiNode<RsPatBinding>) {
        let db = self.ctx.db;
        let file_id = self.ctx.editor.file_id();
        let Some(identifier) = binding.syntax_node(db).identifier() else {
            return;
        };
        let range = identifier.text_range();
        let mut usage_ranges: Vec<TextRange> = binding
            .search_references(db, None)
            .iter()
            .filter_map(|reference| {
                let element = reference.element();
                if element.psi().file_id() != Some(file_id) {
                    return None;
                }
                let range_in_element = reference.range_in_element(db);
                let start = element.text_range().start();
                Some(TextRange::new(
                    start + range_in_element.start(),
                    start + range_in_element.end(),
                ))
            })
            .filter(|usage_range| *usage_range != range)
            .collect();
        usage_ranges.sort_by_key(|usage_range| usage_range.start());
        usage_ranges.dedup();

        let mut segments = vec![TemplateSegment {
            range,
            variable: SmolStr::new_static(NEW_VARIABLE),
            expression: TemplateExpression::Original,
            always_stop_at: true,
        }];
        segments.extend(usage_ranges.into_iter().map(|usage_range| TemplateSegment {
            range: usage_range,
            variable: SmolStr::new_static(NEW_VARIABLE_USAGE),
            expression: TemplateExpression::Variable(SmolStr::new_static(NEW_VARIABLE)),
            always_stop_at: false,
        }));
        let template = InlineTemplate { range, segments };
        let editor = &mut *self.ctx.editor;
        let selection = editor.selection_range();
        let caret = editor.add_range_marker(
            RangeMarker::new(TextRange::empty(editor.caret_offset())).greedy(true, true),
        );
        let result = editor.run_template(template, Vec::new());
        if let Some(caret_range) = editor.marker_range(caret) {
            editor.move_caret_to_offset(caret_range.end());
        }
        editor.dispose_range_marker(caret);
        match selection {
            Some(selection) => editor.set_selection(selection.start(), selection.end()),
            None => editor.remove_selection(),
        }
        if let Err(error) = result {
            tracing::error!("cannot rename the introduced variable: {error}");
        }
    }
}

fn text_len(text: &str) -> TextSize {
    TextSize::of(text)
}

/// The `let` starting at `offset`, or the first `let` of the block starting there.
fn find_let(
    db: &RoverDb,
    file_id: FileId,
    offset: TextSize,
    in_block: bool,
) -> Option<PsiNode<RsLetDecl>> {
    let root = db.rust_syntax(file_id)?;
    let parent = root.token_at_offset(offset).right_biased()?.parent()?;
    let let_decl = if in_block {
        RsBlock::cast(parent)?
            .syntax()
            .children()
            .find_map(RsLetDecl::cast)?
    } else {
        RsLetDecl::cast(parent)?
    };
    Some(PsiNode::new(let_decl))
}

/// An anchor point is surrounding element before the block scope, which is used to scope the
/// insertion of the new let binding.
fn find_anchor(
    ctx: &RefactoringContext<'_>,
    exprs: &[PsiNode<RsExpr>],
    chosen_expr: &PsiNode<RsExpr>,
) -> Option<RsNode> {
    let db = ctx.db;
    let chosen = chosen_expr.syntax(db);
    let common_parent = exprs.iter().try_fold(chosen.clone(), |common, expr| {
        find_common_parent(&common, &expr.syntax(db))
    })?;
    let first_expr = exprs
        .iter()
        .min_by_key(|expr| expr.text_range().start())
        .map_or(chosen, |expr| expr.syntax(db));

    let block = common_parent.ancestors().find_map(RsBlock::cast)?;
    let anchor = SyntaxElement::from(first_expr).get_topmost_parent_inside(block.syntax());
    RsNode::cast(anchor.into_node()?)
}

/// The innermost node containing `a` and `b`, IntelliJ's `PsiTreeUtil.findCommonParent`.
fn find_common_parent(a: &SyntaxNode, b: &SyntaxNode) -> Option<SyntaxNode> {
    let ancestors: Vec<SyntaxNode> = b.ancestors().collect();
    a.ancestors().find(|node| ancestors.contains(node))
}
