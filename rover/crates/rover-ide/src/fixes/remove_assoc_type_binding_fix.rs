//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/RemoveAssocTypeBindingFix.kt

use rover_base::bundle::RsBundle;
use rover_base::text::{TextRange, TextSize};
use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::psi::ext::RsElementExt;
use rover_db::edit::PsiTransactionError;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::fixes::add_remaining_arms_fix::reformat_ranges;
use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Removes an associated type binding, and the generic argument list if it becomes empty.
#[derive(Debug, Clone)]
pub struct RemoveAssocTypeBindingFix {
    binding: PsiNode<RsNode>,
}

impl RemoveAssocTypeBindingFix {
    pub fn new(binding: PsiNode<RsNode>) -> RemoveAssocTypeBindingFix {
        RemoveAssocTypeBindingFix { binding }
    }
}

impl RsQuickFixBase for RemoveAssocTypeBindingFix {
    type Element = PsiNode<RsNode>;

    fn element(&self) -> &PsiNode<RsNode> {
        &self.binding
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.remove.redundant.associated.type", &[])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsNode>) {
        let db = ctx.db;
        let binding = element.syntax(db);
        if binding.kind() != SyntaxKind::ASSOC_TYPE_BINDING.raw() {
            return;
        }
        let parent = binding
            .parent()
            .filter(|parent| parent.kind() == SyntaxKind::TYPE_ARGUMENT_LIST.raw());

        let mut editor = SyntaxEditor::new(binding.clone());
        element.delete_with_surrounding_comma_and_whitespace(db, &mut editor);

        if let Some(parent) = parent
            && parent.children().all(|child| child == binding)
        {
            editor.delete(parent);
        }
        if let Err(error) = commit_and_reformat_junctions(ctx, editor) {
            tracing::error!("cannot remove the associated type binding: {error}");
        }
    }
}

/// Commits the edit built by `editor` and reformats the places where it inserted text,
/// IntelliJ's postponed reformatting of the changed PSI elements.
pub(crate) fn commit_and_reformat_junctions(
    ctx: &mut ActionContext<'_>,
    editor: SyntaxEditor,
) -> Result<(), PsiTransactionError> {
    let file_id = editor
        .root()
        .file_id()
        .ok_or(PsiTransactionError::DetachedTree)?;
    let edit = editor.finish()?.text_edit;
    let mut shift = 0i64;
    let mut junctions = Vec::new();
    for indel in edit.iter() {
        let start = i64::from(u32::from(indel.delete.start())) + shift;
        let inserted = TextSize::of(&indel.insert);
        if inserted > TextSize::new(0)
            && let Ok(start) = u32::try_from(start)
        {
            junctions.push(TextRange::at(TextSize::new(start), inserted));
        }
        shift += i64::from(u32::from(inserted)) - i64::from(u32::from(indel.delete.len()));
    }
    ctx.transaction.add_file_edit(file_id, edit)?;
    ctx.commit()?;
    reformat_ranges(ctx, file_id, &junctions)
}
