//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/ImplementDisplayFix.kt

use rover_base::bundle::RsBundle;
use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_core::import::RsImportHelper;
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::{
    AnyRsQualifiedNamedElement, RsElementExt, RsGenericDeclaration, RsNamedElement,
};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::resolve::{KnownItemsRsElementExt, TYPES};
use rover_core::types::ty::AnyRsStructOrEnumItemElement;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsImplItem;
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::text_edit::{Indel, TextEdit};

use crate::fixes::add_remaining_arms_fix::inserted_ranges;
use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::formatter::settings::RsCodeStyleSettings;
use crate::formatter::{CodeStyleSettings, RsFormattingModelBuilder};
use crate::framework::action::ActionContext;
use crate::framework::{CommonCodeStyleSettings, format_ranges};
use crate::refactoring::implement_members::generate_missing_trait_members;
use crate::utils::PsiInsertionPlace;
use crate::utils::import::ImportUtilsImportCandidateExt;

/// Adds an `impl Display` for a struct or an enum, importing `Display` if needed, and generates
/// its members.
#[derive(Debug, Clone)]
pub struct ImplementDisplayFix {
    adt: AnyRsStructOrEnumItemElement,
    text: String,
}

impl ImplementDisplayFix {
    pub fn new(db: &RoverDb, adt: AnyRsStructOrEnumItemElement) -> ImplementDisplayFix {
        let text = ImplementDisplayFix::fix_text(db, &adt);
        ImplementDisplayFix { adt, text }
    }

    /// "Implement `Display` trait for `name`".
    fn fix_text(db: &RoverDb, adt: &AnyRsStructOrEnumItemElement) -> String {
        let name = adt.name(db).unwrap_or_default();
        RsBundle::message(
            "intention.name.implement.display.trait.for",
            &[&name.as_str()],
        )
    }
}

impl RsQuickFixBase for ImplementDisplayFix {
    type Element = AnyRsStructOrEnumItemElement;

    fn element(&self) -> &AnyRsStructOrEnumItemElement {
        &self.adt
    }

    fn family_name(&self) -> String {
        self.text.clone()
    }

    fn text(&self) -> String {
        self.text.clone()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &AnyRsStructOrEnumItemElement) {
        let db = ctx.db;
        let known_items = element.known_items(db);

        let Some(display) = known_items.display(db) else {
            return;
        };
        let (display_name, import_display) = match element.find_in_scope(db, "Display", TYPES) {
            Some(found) if found.node_key() == display.node_key() => ("Display", false),
            None => ("Display", true),
            Some(_) => ("std::fmt::Display", false),
        };

        let Some(place_for_impl) = PsiInsertionPlace::for_item_in_the_scope_of(db, element) else {
            return;
        };
        let Some(name) = element.name(db) else {
            return;
        };
        let type_parameter_list = element.type_parameter_list(db).map(|it| it.syntax_node(db));
        let where_clause = element.where_clause(db).map(|it| it.syntax_node(db));
        let created_impl = RsPsiFactory::new().create_trait_impl_item(
            &name,
            display_name,
            type_parameter_list.as_ref(),
            where_clause.as_ref(),
        );

        let mut editor = SyntaxEditor::new(place_for_impl.root());
        let Some(file_id) = editor.root().file_id() else {
            return;
        };
        if import_display {
            RsImportHelper::import_element(
                db,
                element,
                AnyRsQualifiedNamedElement::TraitItem(display),
                &mut |candidate| candidate.import(db, &mut editor, element),
            );
        }
        place_for_impl.insert(&mut editor, created_impl.syntax().clone());
        let edit = match editor.finish() {
            Ok(edit) => edit.text_edit,
            Err(error) => {
                tracing::error!("cannot implement `Display`: {error}");
                return;
            }
        };
        let Some(range) = inserted_range(&edit, &created_impl.syntax().text()) else {
            return;
        };
        let imports: Vec<TextRange> = inserted_ranges(&edit)
            .into_iter()
            .filter(|it| it.intersect(range).is_none())
            .collect();
        if commit(ctx, file_id, edit).is_none() {
            return;
        }

        let Some(text) = db.file_text(file_id) else {
            return;
        };
        let Some(edit) = spacing_edit(&text, range) else {
            return;
        };
        let imports: Vec<TextRange> = imports.iter().map(|&it| shift_range(&edit, it)).collect();
        let range = shift_range(&edit, range);
        if commit(ctx, file_id, edit).is_none() {
            return;
        }

        let Some(text) = db.file_text(file_id) else {
            return;
        };
        let Some(root) = db.rust_syntax(file_id) else {
            return;
        };
        let settings = CodeStyleSettings::new(
            CommonCodeStyleSettings::default(),
            RsCodeStyleSettings::default(),
        );
        let model = RsFormattingModelBuilder.create_model(&root, &settings);
        let ranges: Vec<TextRange> = imports.into_iter().chain([range]).collect();
        let edit = format_ranges(&*model, &text, &ranges, settings.common_settings());
        let range = shift_range(&edit, range);
        if commit(ctx, file_id, edit).is_none() {
            return;
        }

        let Some(inserted_impl) = find_impl(db, file_id, range) else {
            return;
        };
        let Some(trait_ref) = inserted_impl.trait_ref(db) else {
            return;
        };
        generate_missing_trait_members(ctx, &inserted_impl, &trait_ref);
    }
}

fn find_impl(db: &RoverDb, file_id: FileId, range: TextRange) -> Option<PsiNode<RsImplItem>> {
    let root = db.rust_syntax(file_id)?;
    let element = root.covering_element(range);
    let node = element.as_node().cloned().or_else(|| element.parent())?;
    node.ancestors()
        .take_while(|it| it.text_range() == range)
        .find_map(RsImplItem::cast)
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
        tracing::error!("cannot implement `Display`: {error}");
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

/// Separates the item at `range` from the neighbouring items with blank lines.
fn spacing_edit(text: &str, range: TextRange) -> Option<TextEdit> {
    const WHITESPACE: [char; 4] = [' ', '\t', '\n', '\r'];
    let start = usize::from(range.start());
    let end = usize::from(range.end());

    let before = text[..start].trim_end_matches(WHITESPACE);
    let newlines_before = match before {
        "" => 0,
        _ if before.ends_with('{') => 1,
        _ => 2,
    };
    let after = text[end..].trim_start_matches(WHITESPACE);
    let newlines_after = if after.is_empty() || after.starts_with('}') {
        1
    } else {
        2
    };

    let before_range = TextRange::new(TextSize::of(before), range.start());
    let after_range = TextRange::new(range.end(), TextSize::of(text) - TextSize::of(after));
    TextEdit::from_indels(vec![
        Indel::replace(before_range, "\n".repeat(newlines_before)),
        Indel::replace(after_range, "\n".repeat(newlines_after)),
    ])
    .ok()
}
