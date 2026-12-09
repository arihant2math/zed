//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/implementMembers/ImplementMembersHandler.kt

use rover_base::openapiext::Testmark;
use rover_core::psi::element::{PsiElement, PsiNode, RsNode};
use rover_core::psi::rs_file::RsFileBase;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsImplItem;
use rover_syntax::red::SyntaxToken;

use crate::framework::action::find_element_at;
use crate::framework::editor::Editor;
use crate::framework::refactoring::{RefactoringContext, RefactoringHandler};
use crate::refactoring::implement_members::impl_::generate_trait_members;

pub struct ImplementMembersHandler;

impl RefactoringHandler for ImplementMembersHandler {
    fn is_available_on_element_in_editor_and_file(
        &self,
        db: &RoverDb,
        element: &SyntaxToken,
        _editor: &Editor,
        file: &RsFileBase,
    ) -> bool {
        if file.as_file().is_none() {
            return false;
        }
        let impl_item = element.parent().and_then(|parent| {
            PsiNode::new(RsNode::from(parent)).ancestor_or_self::<PsiNode<RsImplItem>>(db)
        });
        if impl_item.is_none() {
            ImplementMembersMarks::NO_IMPL_IN_HANDLER.hit();
            return false;
        }
        true
    }

    fn invoke(&self, ctx: &mut RefactoringContext<'_>) {
        let Some(root) = ctx.db.rust_syntax(ctx.editor.file_id()) else {
            return;
        };
        let impl_item = find_element_at(&root, ctx.editor.caret_offset())
            .and_then(|element| element.parent())
            .and_then(|parent| {
                PsiNode::new(RsNode::from(parent)).ancestor_or_self::<PsiNode<RsImplItem>>(ctx.db)
            });
        let Some(impl_item) = impl_item else {
            tracing::error!("No impl trait item");
            return;
        };
        generate_trait_members(
            ctx.db,
            &impl_item,
            Some(&mut *ctx.editor),
            &mut *ctx.ui,
            &mut ctx.transaction,
        );
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ImplementMembersMarks;

impl ImplementMembersMarks {
    pub const NO_IMPL_IN_HANDLER: Testmark = Testmark::new("NoImplInHandler");
}
