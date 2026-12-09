//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/extractStructFields/RsExtractStructFieldsAction.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::RsStructItemExt;
use rover_core::psi::rs_file::RsFileBase;
use rover_core::types::Substitution;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsStructItem;
use rover_syntax::red::SyntaxToken;

use crate::framework::action::find_element_at;
use crate::framework::editor::Editor;
use crate::framework::refactoring::{
    RefactoringConflict, RefactoringContext, RefactoringHandler, RefactoringPrepareData,
    RefactoringUi, RefactoringUserInput,
};
use crate::refactoring::extract_struct_fields::rs_extract_struct_fields_processor::RsExtractStructFieldsProcessor;
use crate::refactoring::extract_struct_fields::ui::show_extract_struct_fields_dialog;
use crate::refactoring::generate::{StructMember, show_struct_member_chooser_dialog};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RsExtractStructFieldsContext {
    pub struct_: PsiNode<RsStructItem>,
    pub fields: Vec<StructMember>,
    pub name: String,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct RsExtractStructFieldsAction;

impl RefactoringHandler for RsExtractStructFieldsAction {
    fn is_available_on_element_in_editor_and_file(
        &self,
        db: &RoverDb,
        _element: &SyntaxToken,
        editor: &Editor,
        file: &RsFileBase,
    ) -> bool {
        find_applicable_context(db, editor, file).is_some()
    }

    fn invoke(&self, ctx: &mut RefactoringContext<'_>) {
        let db = ctx.db;
        let Some(struct_) = find_applicable_context(db, ctx.editor, &ctx.file) else {
            return;
        };
        let fields = StructMember::from_struct(db, &struct_, &Substitution::empty());

        let Some(chosen_fields) = show_struct_member_chooser_dialog(
            db,
            &mut UiRef(&mut *ctx.ui),
            &struct_,
            &fields,
            &RsBundle::message("action.Rust.RsExtractStructFields.choose.fields.title", &[]),
            false,
        ) else {
            return;
        };
        if chosen_fields.is_empty() {
            return;
        }

        let Some(name) = show_extract_struct_fields_dialog(&mut *ctx.ui) else {
            return;
        };
        let processor = RsExtractStructFieldsProcessor::new(RsExtractStructFieldsContext {
            struct_,
            fields: chosen_fields,
            name,
        });
        processor.run(ctx);
    }
}

struct UiRef<'a>(&'a mut dyn RefactoringUi);

impl RefactoringUi for UiRef<'_> {
    fn request(&mut self, data: RefactoringPrepareData) -> Option<RefactoringUserInput> {
        self.0.request(data)
    }

    fn confirm_conflicts(&mut self, conflicts: &[RefactoringConflict]) -> bool {
        self.0.confirm_conflicts(conflicts)
    }
}

fn find_applicable_context(
    db: &RoverDb,
    editor: &Editor,
    file: &RsFileBase,
) -> Option<PsiNode<RsStructItem>> {
    let token = find_element_at(&file.syntax(db), editor.caret_offset())?;
    let parent = PsiNode::new(RsNode::from(token.parent()?));
    let struct_ = parent.ancestor_or_self::<PsiNode<RsStructItem>>(db)?;
    if struct_.is_tuple_struct(db) {
        return None;
    }
    let fields = struct_.block_fields(db)?;
    if fields.named_field_decl_list(db).is_empty() {
        return None;
    }
    Some(struct_)
}
