//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/AddImplIntention.kt

use rover_base::bundle::RsBundle;
use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_core::psi::element::{FromPsiNode, PsiNode, RsNode};
use rover_core::psi::ext::{AnyRsStructOrEnumItemElement, RsGenericDeclaration, RsNamedElement};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsImplItem;
use rover_syntax::red::{SyntaxNode, SyntaxToken};
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::text_edit::{Indel, TextEdit};

use crate::formatter::settings::RsCodeStyleSettings;
use crate::formatter::{CodeStyleSettings, RsFormattingModelBuilder};
use crate::framework::action::ActionContext;
use crate::framework::editor::Editor;
use crate::framework::{CommonCodeStyleSettings, EditorExt, format_ranges};
use crate::intentions::RsElementBaseIntentionAction;
use crate::utils::PsiInsertionPlace;

#[derive(Debug, Clone, Copy, Default)]
pub struct AddImplIntention;

pub struct AddImplIntentionContext {
    pub type_: AnyRsStructOrEnumItemElement,
    pub type_name: String,
    pub place_for_impl: PsiInsertionPlace,
}

impl RsElementBaseIntentionAction for AddImplIntention {
    type Ctx = AddImplIntentionContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.add.impl.block", &[])
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        _editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<AddImplIntentionContext> {
        let struct_ = element.parent_ancestors().find_map(|node| {
            AnyRsStructOrEnumItemElement::from_psi_node(PsiNode::new(RsNode::from(node)))
        })?;
        let type_name = struct_.name(db)?;
        let place_for_impl = PsiInsertionPlace::for_item_in_the_scope_of(db, &struct_)?;
        Some(AddImplIntentionContext {
            type_: struct_,
            type_name: type_name.to_string(),
            place_for_impl,
        })
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: AddImplIntentionContext) {
        let db = ctx.db;
        let type_parameter_list = applicable
            .type_
            .type_parameter_list(db)
            .map(|it| it.syntax_node(db));
        let where_clause = applicable
            .type_
            .where_clause(db)
            .map(|it| it.syntax_node(db));
        let new_impl = RsPsiFactory::new().create_inherent_impl_item(
            &applicable.type_name,
            type_parameter_list.as_ref(),
            where_clause.as_ref(),
        );
        let Some(inserted_impl) = insert_impl(ctx, &applicable.place_for_impl, new_impl.syntax())
        else {
            return;
        };
        if let Some(editor) = ctx.editor() {
            let offset = inserted_impl.text_range().end() - TextSize::new(1);
            editor.move_caret_to_offset_with_context(db, &inserted_impl, offset);
        }
    }
}

/// Inserts `impl_` at `place`, separates it from the neighbouring items with blank lines and
/// formats it. Returns the impl in the committed file.
pub(crate) fn insert_impl(
    ctx: &mut ActionContext<'_>,
    place: &PsiInsertionPlace,
    impl_: &SyntaxNode,
) -> Option<PsiNode<RsImplItem>> {
    let db = ctx.db;
    let mut editor = SyntaxEditor::new(place.root());
    let file_id = editor.root().file_id()?;
    place.insert(&mut editor, impl_.clone());
    let edit = match editor.finish() {
        Ok(edit) => edit.text_edit,
        Err(error) => {
            tracing::error!("cannot insert an impl: {error}");
            return None;
        }
    };
    let range = inserted_range(&edit, &impl_.text())?;
    commit(ctx, file_id, edit)?;

    let range = separate_and_format(ctx, file_id, range)?;
    impl_at(db, file_id, range)
}

/// Puts blank lines between the item at `range` and its neighbours and formats it. Returns the
/// new range of the item.
fn separate_and_format(
    ctx: &mut ActionContext<'_>,
    file_id: FileId,
    range: TextRange,
) -> Option<TextRange> {
    let db = ctx.db;
    let text = db.file_text(file_id)?;
    let edit = spacing_edit(&text, range);
    let range = shift_range(&edit, range);
    commit(ctx, file_id, edit)?;

    let text = db.file_text(file_id)?;
    let settings = CodeStyleSettings::new(
        CommonCodeStyleSettings::default(),
        RsCodeStyleSettings::default(),
    );
    let model = RsFormattingModelBuilder.create_model(&db.rust_syntax(file_id)?, &settings);
    let edit = format_ranges(&*model, &text, &[range], settings.common_settings());
    let range = shift_range(&edit, range);
    commit(ctx, file_id, edit)?;
    Some(range)
}

fn impl_at(db: &RoverDb, file_id: FileId, range: TextRange) -> Option<PsiNode<RsImplItem>> {
    let root = db.rust_syntax(file_id)?;
    let element = root.covering_element(range);
    let node = element.as_node().cloned().or_else(|| element.parent())?;
    node.ancestors()
        .find(|it| it.text_range() == range)
        .and_then(RsImplItem::cast)
        .map(PsiNode::new)
}

fn commit(ctx: &mut ActionContext<'_>, file_id: FileId, edit: TextEdit) -> Option<()> {
    if edit.is_empty() {
        return Some(());
    }
    let result = ctx
        .transaction
        .add_file_edit(file_id, edit)
        .map_err(Into::into)
        .and_then(|()| ctx.commit());
    if let Err(error) = result {
        tracing::error!("cannot insert an impl: {error}");
        return None;
    }
    Some(())
}

/// Where `text` ends up after applying `edit`, if it is a part of the text inserted by `edit`.
fn inserted_range(edit: &TextEdit, text: &str) -> Option<TextRange> {
    let mut shift = 0i64;
    for indel in edit {
        if let Some(position) = indel.insert.find(text) {
            let start = i64::from(u32::from(indel.delete.start())) + shift + position as i64;
            return Some(TextRange::at(
                TextSize::new(u32::try_from(start).ok()?),
                TextSize::of(text),
            ));
        }
        shift += i64::from(u32::from(TextSize::of(&indel.insert)))
            - i64::from(u32::from(indel.delete.len()));
    }
    None
}

/// Where `range` ends up after applying `edit` which does not replace the text at its bounds,
/// but may insert text before the range and change whitespace around it and inside of it.
fn shift_range(edit: &TextEdit, range: TextRange) -> TextRange {
    let delta = |indel: &Indel| {
        i64::from(u32::from(TextSize::of(&indel.insert))) - i64::from(u32::from(indel.delete.len()))
    };
    let mut start = i64::from(u32::from(range.start()));
    let mut len = i64::from(u32::from(range.len()));
    for indel in edit {
        if indel.delete.end() <= range.start() {
            start += delta(indel);
        } else if indel.delete.start() >= range.start()
            && indel.delete.start() < range.end()
            && indel.delete.end() <= range.end()
        {
            len += delta(indel);
        }
    }
    TextRange::at(
        TextSize::new(u32::try_from(start).unwrap_or_default()),
        TextSize::new(u32::try_from(len).unwrap_or_default()),
    )
}

/// Separates the item at `range` from the neighbouring items with blank lines. The end of the
/// file keeps its whitespace.
fn spacing_edit(text: &str, range: TextRange) -> TextEdit {
    const WHITESPACE: [char; 4] = [' ', '\t', '\n', '\r'];
    let start = usize::from(range.start());
    let end = usize::from(range.end());
    let mut indels = Vec::new();

    let before = text[..start].trim_end_matches(WHITESPACE);
    let newlines_before = match before {
        "" => 0,
        _ if before.ends_with('{') => 1,
        _ => 2,
    };
    let before_range = TextRange::new(TextSize::of(before), range.start());
    indels.push(Indel::replace(before_range, "\n".repeat(newlines_before)));

    let after = text[end..].trim_start_matches(WHITESPACE);
    if !after.is_empty() {
        let newlines_after = if after.starts_with('}') { 1 } else { 2 };
        let after_range = TextRange::new(range.end(), TextSize::of(text) - TextSize::of(after));
        indels.push(Indel::replace(after_range, "\n".repeat(newlines_after)));
    }
    TextEdit::from_indels(indels).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use rover_base::vfs::VfsPath;
    use rover_db::Change;

    use super::*;

    fn range(start: u32, end: u32) -> TextRange {
        TextRange::new(TextSize::new(start), TextSize::new(end))
    }

    #[test]
    fn spacing_separates_items_with_blank_lines() {
        let text = "struct S;impl S {}fn b() {}";
        assert_eq!(
            spacing_edit(text, range(9, 18)).apply(text),
            "struct S;\n\nimpl S {}\n\nfn b() {}"
        );
    }

    #[test]
    fn spacing_keeps_the_end_of_the_file() {
        let text = "struct S;\n  impl S {}";
        assert_eq!(
            spacing_edit(text, range(12, 21)).apply(text),
            "struct S;\n\nimpl S {}"
        );
        let text = "mod m {struct S;impl S {}\n}";
        assert_eq!(
            spacing_edit(text, range(16, 25)).apply(text),
            "mod m {struct S;\n\nimpl S {}\n}"
        );
    }

    #[test]
    fn inserted_item_is_formatted() {
        let db = RoverDb::new();
        let path = VfsPath::new_memory("/main.rs");
        let text = "struct Hey {\n    var: i32\n}impl Hey   {  }";
        db.apply_change(Change::new().set_file_text(path.clone(), text).clone())
            .unwrap();
        let file_id = db.vfs().file_id(&path).unwrap();
        let mut ctx = ActionContext::new(&db);
        let range = separate_and_format(&mut ctx, file_id, range(27, 42)).unwrap();
        let text = db.file_text(file_id).unwrap();
        assert_eq!(&text[range], "impl Hey {}");
        assert_eq!(&*text, "struct Hey {\n    var: i32\n}\n\nimpl Hey {}");
    }
}
