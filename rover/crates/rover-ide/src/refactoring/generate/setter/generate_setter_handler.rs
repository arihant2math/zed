//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/generate/setter/GenerateSetterHandler.kt

use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::RsNamedElement;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::types::Substitution;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsFunction, RsImplItem, RsMembers, RsStructItem};
use rover_syntax::red::SyntaxElement;
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::text_edit::TextEdit;

use crate::formatter::settings::RsCodeStyleSettings;
use crate::formatter::{CodeStyleSettings, RsFormattingModelBuilder};
use crate::framework::refactoring::RefactoringContext;
use crate::framework::{CommonCodeStyleSettings, format_ranges};
use crate::refactoring::generate::{
    BaseGenerateAction, BaseGenerateHandler, GenerateAccessorHandler, StructMember,
};

#[derive(Debug, Clone, Copy, Default)]
pub struct GenerateSetterAction;

impl BaseGenerateAction for GenerateSetterAction {
    fn handler(&self) -> &dyn BaseGenerateHandler {
        &GenerateSetterHandler
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct GenerateSetterHandler;

impl GenerateAccessorHandler for GenerateSetterHandler {
    fn dialog_title(&self) -> &str {
        "Select Fields to Generate Setters"
    }

    fn generate_accessors(
        &self,
        ctx: &mut RefactoringContext<'_>,
        struct_: &PsiNode<RsStructItem>,
        impl_block: Option<&PsiNode<RsImplItem>>,
        chosen_fields: &[StructMember],
        _substitution: &Substitution,
    ) -> Option<Vec<PsiNode<RsFunction>>> {
        let db = ctx.db;
        let struct_name = struct_.name(db)?;
        let psi_factory = RsPsiFactory::new();
        let impl_ =
            self.get_or_create_impl_block(ctx, impl_block, &psi_factory, &struct_name, struct_);

        let accessors: Vec<RsFunction> = chosen_fields
            .iter()
            .map(|member| {
                let field_name = &member.argument_identifier;
                let type_str = &member.type_reference_text;
                let signature = format!(
                    "pub fn {}(&mut self, {field_name}: {type_str})",
                    self.method_name(member)
                );
                let body = format!("self.{field_name} = {field_name};");
                psi_factory.create_trait_method_member(&format!("{signature} {{\n{body}\n}}"))
            })
            .collect();
        insert_accessors(ctx, &impl_, &accessors, &psi_factory)
    }

    fn method_name(&self, member: &StructMember) -> String {
        format!("set_{}", member.argument_identifier)
    }
}

/// Adds `accessors` to the end of the members of `impl_` and returns them as they are in the
/// file afterwards.
fn insert_accessors(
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
    let before_rbrace = rbrace
        .prev_sibling_or_token()
        .filter(|it| it.kind() == SyntaxKind::WHITE_SPACE.raw());
    let on_own_line = before_rbrace
        .as_ref()
        .is_some_and(|it| it.as_token().is_some_and(|it| it.text().contains('\n')));
    let anchor = before_rbrace.unwrap_or_else(|| SyntaxElement::from(rbrace));

    let mut editor = SyntaxEditor::new(members.clone());
    let mut new_elements = Vec::new();
    for accessor in accessors {
        new_elements.push(psi_factory.create_newline().into());
        new_elements.push(accessor.syntax().clone().into());
    }
    if !on_own_line {
        new_elements.push(psi_factory.create_newline().into());
    }
    editor.insert_all_before(anchor, new_elements);
    let edit = match editor.finish() {
        Ok(edit) => edit.text_edit,
        Err(error) => {
            tracing::error!("cannot generate accessors: {error}");
            return None;
        }
    };
    let members_range = TextRange::new(
        members.text_range().start(),
        shifted_end(&edit, members.text_range().end()),
    );
    commit(ctx, file_id, edit)?;
    format_members(ctx, file_id, members_range)?;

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

fn shifted_end(edit: &TextEdit, end: TextSize) -> TextSize {
    let delta: i64 = edit
        .iter()
        .map(|indel| {
            i64::from(u32::from(TextSize::of(&indel.insert)))
                - i64::from(u32::from(indel.delete.len()))
        })
        .sum();
    let end = i64::from(u32::from(end)) + delta;
    TextSize::new(u32::try_from(end).unwrap_or_default())
}

fn format_members(
    ctx: &mut RefactoringContext<'_>,
    file_id: FileId,
    range: TextRange,
) -> Option<()> {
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
