//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/generate/BaseGenerateHandler.kt

use rover_core::psi::element::PsiNode;
use rover_core::psi::rs_file::RsFileBase;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::types::Substitution;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsImplItem, RsStructItem};
use rover_syntax::red::SyntaxToken;

use crate::framework::editor::Editor;
use crate::framework::refactoring::{RefactoringContext, RefactoringHandler};
use crate::refactoring::generate::struct_member::StructMember;

/// A "Generate" action: a [`RefactoringHandler`] delegating to a [`BaseGenerateHandler`].
pub trait BaseGenerateAction: Send + Sync {
    fn handler(&self) -> &dyn BaseGenerateHandler;

    fn is_valid_for_file(&self, db: &RoverDb, editor: &Editor, file: &RsFileBase) -> bool {
        self.handler().is_valid_for(db, editor, file)
    }
}

impl<T: BaseGenerateAction> RefactoringHandler for T {
    fn is_available_on_element_in_editor_and_file(
        &self,
        db: &RoverDb,
        _element: &SyntaxToken,
        editor: &Editor,
        file: &RsFileBase,
    ) -> bool {
        self.is_valid_for_file(db, editor, file)
    }

    fn invoke(&self, ctx: &mut RefactoringContext<'_>) {
        self.handler().invoke(ctx)
    }
}

#[derive(Debug, Clone)]
pub struct Context {
    pub struct_: PsiNode<RsStructItem>,
    pub fields: Vec<StructMember>,
    pub substitution: Substitution,
    pub impl_block: Option<PsiNode<RsImplItem>>,
}

pub trait BaseGenerateHandler {
    fn allow_empty_selection(&self) -> bool {
        false
    }

    fn dialog_title(&self) -> &str;

    fn is_valid_for(&self, db: &RoverDb, editor: &Editor, file: &RsFileBase) -> bool {
        get_context(self, db, editor, file).is_some()
    }

    fn invoke(&self, ctx: &mut RefactoringContext<'_>) {
        let (db, file) = (ctx.db, ctx.file.clone());
        let Some(context) = get_context(self, db, ctx.editor, &file) else {
            return;
        };
        select_members(self, ctx, &context);
    }

    fn get_or_create_impl_block(
        &self,
        ctx: &mut RefactoringContext<'_>,
        impl_block: Option<&PsiNode<RsImplItem>>,
        psi_factory: &RsPsiFactory,
        struct_name: &str,
        struct_: &PsiNode<RsStructItem>,
    ) -> PsiNode<RsImplItem> {
        todo!()
    }

    fn is_impl_block_valid(&self, db: &RoverDb, impl_: &PsiNode<RsImplItem>) -> bool {
        impl_.trait_ref(db).is_none()
    }

    fn is_struct_valid(&self, db: &RoverDb, struct_: &PsiNode<RsStructItem>) -> bool {
        true
    }

    fn is_field_valid(
        &self,
        db: &RoverDb,
        member: &StructMember,
        impl_: Option<&PsiNode<RsImplItem>>,
    ) -> bool {
        true
    }

    fn allow_empty_fields(&self) -> bool {
        false
    }

    fn perform_refactoring(
        &self,
        ctx: &mut RefactoringContext<'_>,
        struct_: &PsiNode<RsStructItem>,
        impl_block: Option<&PsiNode<RsImplItem>>,
        chosen_fields: &[StructMember],
        substitution: &Substitution,
    );
}

fn get_context<H: BaseGenerateHandler + ?Sized>(
    handler: &H,
    db: &RoverDb,
    editor: &Editor,
    file: &RsFileBase,
) -> Option<Context> {
    todo!()
}

fn select_members<H: BaseGenerateHandler + ?Sized>(
    handler: &H,
    ctx: &mut RefactoringContext<'_>,
    context: &Context,
) {
    todo!()
}

/// Try to find an impl item that is a sibling of the given `struct_`.
/// Works on a best effort basis, if the impl block has any generics, it will not be considered.
fn find_sibling_impl_item(
    db: &RoverDb,
    struct_: &PsiNode<RsStructItem>,
) -> Option<PsiNode<RsImplItem>> {
    todo!()
}
