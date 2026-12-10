//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/surroundWith/expression/RsExpressionSurrounderBase.kt

use rover_base::ids::FileId;
use rover_base::text::TextRange;
use rover_base::text::TextSize;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_db::RoverDb;
use rover_db::edit::PsiTransactionError;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsExpr;
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::text_edit::TextEdit;

use crate::formatter::settings::RsCodeStyleSettings;
use crate::formatter::{CodeStyleSettings, RsFormattingModelBuilder};
use crate::framework::{ActionContext, CommonCodeStyleSettings, Surrounder, format_ranges};

/// A [`Surrounder`] that wraps the selected expression into the template expression of
/// type [`Self::Expr`]. The expression is moved to the place returned by
/// [`Self::get_wrapped_expression`].
pub trait RsExpressionSurrounderBase: Send + Sync {
    type Expr: AstNode;

    fn get_template_description(&self) -> String;

    fn create_template(&self) -> Self::Expr;

    fn get_wrapped_expression(&self, expression: &Self::Expr) -> RsExpr;

    fn is_applicable_rs_expr(&self, db: &RoverDb, expression: &PsiNode<RsExpr>) -> bool;

    fn do_postprocess_and_get_selection_range(
        &self,
        ctx: &mut ActionContext<'_>,
        expression: &PsiNode<RsNode>,
    ) -> Option<TextRange>;
}

impl<T: RsExpressionSurrounderBase> Surrounder for T {
    fn get_template_description(&self) -> String {
        RsExpressionSurrounderBase::get_template_description(self)
    }

    fn is_applicable(&self, db: &RoverDb, elements: &[SyntaxElement]) -> bool {
        target_expr(elements).is_some_and(|expression| self.is_applicable_rs_expr(db, &expression))
    }

    fn surround_elements(
        &self,
        ctx: &mut ActionContext<'_>,
        elements: &[SyntaxElement],
    ) -> Option<TextRange> {
        let expression = target_expr(elements).expect("invariant: the surrounder is applicable");
        let db = ctx.db;
        let template = self.create_template();
        let wrapped = self.get_wrapped_expression(&template);

        let old = expression.syntax(db);
        let start = old.text_range().start();
        let file_id = old.file_id()?;

        let mut editor = SyntaxEditor::new(old.clone());
        editor.replace(wrapped.syntax().clone(), old.clone());
        editor.replace(old, template.syntax().clone());
        if let Err(error) = ctx.add_syntax_edit(editor).and_then(|()| ctx.commit()) {
            tracing::error!("cannot surround the expression: {error}");
            return None;
        }

        let new_expression = restore_node::<T::Expr>(db, file_id, start)?;
        let range = with_adjacent_whitespace(&new_expression);
        if let Err(error) = reformat(ctx, file_id, range) {
            tracing::error!("cannot reformat the surrounded expression: {error}");
        }
        let new_expression = restore_node::<T::Expr>(db, file_id, start)?;
        self.do_postprocess_and_get_selection_range(
            ctx,
            &PsiNode::new(RsNode::from(new_expression)),
        )
    }
}

/// The range of `node` together with the whitespace around it, which the platform reformats after
/// a PSI replacement.
fn with_adjacent_whitespace(node: &SyntaxNode) -> TextRange {
    let range = node.text_range();
    let whitespace = |token: Option<rover_syntax::red::SyntaxToken>| {
        token.filter(|it| it.kind() == SyntaxKind::WHITE_SPACE.raw())
    };
    let start = whitespace(node.first_token().and_then(|it| it.prev_token()))
        .map_or(range.start(), |it| it.text_range().start());
    let end = whitespace(node.last_token().and_then(|it| it.next_token()))
        .map_or(range.end(), |it| it.text_range().end());
    TextRange::new(start, end)
}

/// The node of type `N` that starts at `offset` in the current version of the file.
fn restore_node<N: AstNode>(db: &RoverDb, file_id: FileId, offset: TextSize) -> Option<SyntaxNode> {
    let token = db
        .rust_syntax(file_id)?
        .token_at_offset(offset)
        .right_biased()?;
    token
        .parent()?
        .ancestors()
        .find(|node| node.text_range().start() == offset && N::can_cast(node.kind()))
}

/// Reformats the code of `expression`, IntelliJ's `CodeInsightUtilCore.forcePsiPostprocessAndRestoreElement`,
/// and returns the node of type `N` that replaces it.
pub(super) fn force_psi_postprocess_and_restore_element<N: AstNode>(
    ctx: &mut ActionContext<'_>,
    expression: &PsiNode<RsNode>,
) -> Option<N> {
    let db = ctx.db;
    let file_id = expression.file_id()?;
    let range = expression.text_range();
    if let Err(error) = reformat(ctx, file_id, range) {
        tracing::error!("cannot reformat the surrounded expression: {error}");
    }
    restore_node::<N>(db, file_id, range.start()).and_then(N::cast)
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

/// Deletes the text of `range`, through the editor if there is one.
pub(super) fn delete_text(ctx: &mut ActionContext<'_>, file_id: FileId, range: TextRange) {
    let result = match ctx.editor() {
        Some(editor) => editor
            .delete_string(range)
            .map_err(PsiTransactionError::from),
        None => ctx
            .transaction
            .add_file_edit(file_id, TextEdit::delete(range))
            .map_err(PsiTransactionError::from),
    };
    if let Err(error) = result {
        tracing::error!("cannot delete the template body: {error}");
    }
}

fn target_expr(elements: &[SyntaxElement]) -> Option<PsiNode<RsExpr>> {
    match elements {
        [element] => element
            .as_node()
            .cloned()
            .and_then(RsExpr::cast)
            .map(PsiNode::new),
        _ => None,
    }
}
