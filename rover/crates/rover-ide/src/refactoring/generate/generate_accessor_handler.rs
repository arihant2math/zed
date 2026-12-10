//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/generate/GenerateAccessorHandler.kt

use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::{
    RsNameIdentifierOwner, RsNamedElement, RsStructItemExt, RsTraitOrImplExt, RsVisibility,
    RsVisible,
};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::types::Substitution;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsFunction, RsImplItem, RsMembers, RsStructItem};
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::text_edit::TextEdit;

use crate::formatter::settings::RsCodeStyleSettings;
use crate::formatter::{CodeStyleSettings, RsFormattingModelBuilder};
use crate::framework::refactoring::RefactoringContext;
use crate::framework::{CommonCodeStyleSettings, format_ranges};
use crate::refactoring::generate::base_generate_handler::BaseGenerateHandler;
use crate::refactoring::generate::struct_member::StructMember;

/// A [`BaseGenerateHandler`] generating accessors for the private fields of a struct with named
/// fields. Implementors get their [`BaseGenerateHandler`] implementation from the blanket impl,
/// so they must not implement it themselves; `dialog_title` is declared here.
pub trait GenerateAccessorHandler {
    fn dialog_title(&self) -> &str;

    /// Return the method name of an accessor for the given field.
    fn method_name(&self, member: &StructMember) -> String;

    fn generate_accessors(
        &self,
        ctx: &mut RefactoringContext<'_>,
        struct_: &PsiNode<RsStructItem>,
        impl_block: Option<&PsiNode<RsImplItem>>,
        chosen_fields: &[StructMember],
        substitution: &Substitution,
    ) -> Option<Vec<PsiNode<RsFunction>>>;
}

impl<T: GenerateAccessorHandler> BaseGenerateHandler for T {
    fn dialog_title(&self) -> &str {
        GenerateAccessorHandler::dialog_title(self)
    }

    fn is_struct_valid(&self, db: &RoverDb, struct_: &PsiNode<RsStructItem>) -> bool {
        if struct_.is_tuple_struct(db) {
            return false;
        }
        struct_
            .block_fields(db)
            .is_some_and(|it| !it.named_field_decl_list(db).is_empty())
    }

    fn is_field_valid(
        &self,
        db: &RoverDb,
        member: &StructMember,
        impl_: Option<&PsiNode<RsImplItem>>,
    ) -> bool {
        if member.field.visibility(db) == RsVisibility::Public {
            return false;
        }
        let method_name = self.method_name(member);
        impl_.is_none_or(|impl_| {
            impl_
                .expanded_members(db)
                .iter()
                .all(|it| it.name(db).is_none_or(|name| name != method_name))
        })
    }

    fn perform_refactoring(
        &self,
        ctx: &mut RefactoringContext<'_>,
        struct_: &PsiNode<RsStructItem>,
        impl_block: Option<&PsiNode<RsImplItem>>,
        chosen_fields: &[StructMember],
        substitution: &Substitution,
    ) {
        let methods =
            self.generate_accessors(ctx, struct_, impl_block, chosen_fields, substitution);
        if let Some(method) = methods.as_ref().and_then(|it| it.first()) {
            let offset = method.text_offset(ctx.db);
            ctx.editor.move_caret_to_offset(offset);
        }
    }
}

/// Adds `accessors` right before the closing brace of the members of `impl_`, reformats them
/// and returns them as they are in the file afterwards.
pub(crate) fn insert_accessors(
    ctx: &mut RefactoringContext<'_>,
    impl_: &PsiNode<RsImplItem>,
    accessors: &[RsFunction],
    psi_factory: &RsPsiFactory,
) -> Option<Vec<PsiNode<RsFunction>>> {
    let db = ctx.db;
    let file_id = impl_.file_id()?;
    let impl_start = impl_.text_range().start();
    let members = impl_.members(db)?.syntax(db);
    let rbrace = RsMembers::cast(members.clone())?.rbrace()?;
    let insertion_offset = rbrace.text_range().start();
    let mut needs_newline = !rbrace.prev_sibling_or_token().is_some_and(|it| {
        it.as_token().is_some_and(|it| {
            it.kind() == SyntaxKind::WHITE_SPACE.raw() && it.text().contains('\n')
        })
    });

    let mut editor = SyntaxEditor::new(members);
    let mut new_elements = Vec::with_capacity(accessors.len() * 2 + 1);
    for accessor in accessors {
        if needs_newline {
            new_elements.push(psi_factory.create_newline().into());
        }
        new_elements.push(accessor.syntax().clone().into());
        needs_newline = true;
    }
    new_elements.push(psi_factory.create_newline().into());
    editor.insert_all_before(rbrace, new_elements);
    let edit = match editor.finish() {
        Ok(edit) => edit.text_edit,
        Err(error) => {
            tracing::error!("cannot generate accessors: {error}");
            return None;
        }
    };
    let inserted_len = edit
        .iter()
        .map(|indel| TextSize::of(&indel.insert))
        .sum::<TextSize>();
    commit(ctx, file_id, edit)?;
    format_range(ctx, file_id, TextRange::at(insertion_offset, inserted_len))?;

    let root = db.rust_syntax(file_id)?;
    let impl_node = root
        .descendants()
        .filter(|it| it.kind() == SyntaxKind::IMPL_ITEM.raw())
        .find(|it| it.text_range().start() == impl_start)?;
    let functions: Vec<RsFunction> = RsImplItem::cast(impl_node)?
        .members()?
        .function_list()
        .collect();
    let skip = functions.len().checked_sub(accessors.len())?;
    Some(functions.into_iter().skip(skip).map(PsiNode::new).collect())
}

fn format_range(ctx: &mut RefactoringContext<'_>, file_id: FileId, range: TextRange) -> Option<()> {
    let db: &RoverDb = ctx.db;
    let text = db.file_text(file_id)?;
    let settings = CodeStyleSettings::new(
        CommonCodeStyleSettings::default(),
        RsCodeStyleSettings::default(),
    );
    let model = RsFormattingModelBuilder.create_model(&db.rust_syntax(file_id)?, &settings);
    let edit = format_ranges(&*model, &text, &[range], settings.common_settings());
    commit(ctx, file_id, edit)
}

fn commit(ctx: &mut RefactoringContext<'_>, file_id: FileId, edit: TextEdit) -> Option<()> {
    if edit.is_empty() {
        return Some(());
    }
    let result = ctx
        .transaction
        .add_file_edit(file_id, edit)
        .map_err(Into::into)
        .and_then(|()| ctx.commit());
    if let Err(error) = result {
        tracing::error!("cannot generate accessors: {error}");
        return None;
    }
    Some(())
}
