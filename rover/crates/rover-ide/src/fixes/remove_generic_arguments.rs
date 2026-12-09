//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/RemoveGenericArguments.kt

use rover_base::bundle::RsBundle;
use rover_base::text::{TextRange, TextSize};
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::AnyRsMethodOrPath;
use rover_db::edit::PsiTransactionError;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsTypeArgumentList;
use rover_syntax::red::SyntaxNode;
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::text_edit::TextEdit;

use crate::fixes::add_remaining_arms_fix::reformat_ranges;
use crate::fixes::remove_redundant_function_arguments_fix::delete_run_with_surrounding_comma;
use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;
use crate::inspections::rs_wrong_generic_arguments_number_inspection::get_type_arguments_and_declaration;

/// Removes the generic arguments from `start_index` to `end_index` (exclusive), in source order.
#[derive(Debug, Clone)]
pub struct RemoveGenericArguments {
    element: AnyRsMethodOrPath,
    start_index: usize,
    end_index: usize,
}

impl RemoveGenericArguments {
    pub fn new(
        element: AnyRsMethodOrPath,
        start_index: usize,
        end_index: usize,
    ) -> RemoveGenericArguments {
        RemoveGenericArguments {
            element,
            start_index,
            end_index,
        }
    }

    /// Removes the arguments in the range of the fix from `type_arguments`, and the whole list
    /// if it becomes empty.
    fn remove_type_parameters(
        &self,
        ctx: &mut ActionContext<'_>,
        type_arguments: &PsiNode<RsTypeArgumentList>,
    ) {
        let list = type_arguments.syntax_node(ctx.db);
        let mut arguments: Vec<SyntaxNode> = list
            .type_reference_list()
            .map(|it| it.syntax().clone())
            .chain(list.expr_list().map(|it| it.syntax().clone()))
            .collect();
        arguments.sort_by_key(|argument| argument.text_range().start());
        let end = self.end_index.min(arguments.len());
        let start = self.start_index.min(end);
        let removed = &arguments[start..end];

        let mut editor = SyntaxEditor::new(list.syntax().clone());
        delete_run_with_surrounding_comma(ctx.db, &mut editor, removed, false);
        let is_empty = list
            .syntax()
            .children()
            .all(|child| removed.contains(&child));
        if is_empty {
            editor.delete(list.syntax().clone());
        }
        if let Err(error) = apply_and_reformat_changes(ctx, editor) {
            tracing::error!("cannot remove generic arguments: {error}");
        }
    }
}

/// Commits the edit built by `editor` and reformats the whitespace around the changes, like
/// IntelliJ's postponed reformatting after a PSI modification.
pub(crate) fn apply_and_reformat_changes(
    ctx: &mut ActionContext<'_>,
    editor: SyntaxEditor,
) -> Result<(), PsiTransactionError> {
    let file_id = editor
        .root()
        .file_id()
        .ok_or(PsiTransactionError::DetachedTree)?;
    let edit = editor.finish()?.text_edit;
    let changed = changed_ranges(&edit);
    ctx.transaction.add_file_edit(file_id, edit)?;
    ctx.commit()?;
    reformat_ranges(ctx, file_id, &changed)
}

/// The ranges of the text after `edit` that it changed; deletions give empty ranges.
fn changed_ranges(edit: &TextEdit) -> Vec<TextRange> {
    let mut shift = 0i64;
    let mut ranges = Vec::new();
    for indel in edit.iter() {
        let inserted = TextSize::of(&indel.insert);
        let start = i64::from(u32::from(indel.delete.start())) + shift;
        if let Ok(start) = u32::try_from(start) {
            ranges.push(TextRange::at(TextSize::new(start), inserted));
        }
        shift += i64::from(u32::from(inserted)) - i64::from(u32::from(indel.delete.len()));
    }
    ranges
}

impl RsQuickFixBase for RemoveGenericArguments {
    type Element = AnyRsMethodOrPath;

    fn element(&self) -> &AnyRsMethodOrPath {
        &self.element
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.remove.redundant.generic.arguments", &[])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &AnyRsMethodOrPath) {
        let Some((Some(type_arguments), _)) = get_type_arguments_and_declaration(ctx.db, element)
        else {
            return;
        };
        self.remove_type_parameters(ctx, &type_arguments);
    }
}
