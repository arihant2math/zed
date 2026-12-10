//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/createFromUsage/utils.kt

use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_core::import::RsImportHelper;
use rover_core::psi::element::{AnyRsElement, AnyRsMod, PsiNode, RsElement};
use rover_core::psi::ext::{PsiElementExt, RsElementExt, RsPathExt, RsReferenceElement};
use rover_core::types::ty::Ty;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsImplItem, RsPath};
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::text_edit::{Indel, TextEdit};

use crate::formatter::settings::RsCodeStyleSettings;
use crate::formatter::{CodeStyleSettings, RsFormattingModelBuilder};
use crate::framework::{ActionContext, CommonCodeStyleSettings, format_ranges};
use crate::utils::import::ImportUtilsImportCandidateExt;

/// The visibility an item created in `target` needs to be accessible from `source`.
pub fn get_visibility(db: &RoverDb, target: &AnyRsMod, source: &AnyRsMod) -> &'static str {
    if source.containing_crate(db) != target.containing_crate(db) {
        "pub "
    } else if source != target {
        "pub(crate) "
    } else {
        ""
    }
}

fn get_writable_path_target(db: &RoverDb, path: &PsiNode<RsPath>) -> Option<AnyRsElement> {
    path.qualifier(db)?.reference(db)?.resolve(db)
}

/// ```text
/// foo::bar
/// ~~~~~~~~ path
/// ~~~ returning mod
/// ```
pub fn get_writable_path_mod(db: &RoverDb, path: &PsiNode<RsPath>) -> Option<AnyRsMod> {
    if path.qualifier(db).is_none() {
        return path.containing_mod(db);
    }
    get_writable_path_target(db, path)?.cast::<AnyRsMod>()
}

/// Finds either a module, or an ADT which qualifies the passed path.
pub fn get_target_item_for_function_call(
    db: &RoverDb,
    path: &PsiNode<RsPath>,
) -> Option<AnyRsElement> {
    let Some(qualifier) = path.qualifier(db) else {
        return path.containing_mod(db).map(AnyRsElement::from);
    };

    if qualifier.has_cself(db) && !RsPathExt::has_colon_colon(&qualifier, db) {
        let impl_ = qualifier
            .reference(db)
            .and_then(|reference| reference.resolve(db))
            .and_then(|it| it.cast::<PsiNode<RsImplItem>>());
        if let Some(impl_) = impl_
            && impl_.is_context_of(db, path)
        {
            return Some(AnyRsElement::from(impl_));
        }
    }
    get_writable_path_target(db, path)
}

/// A range of a file that follows the edits committed by an intention.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct TrackedRange {
    pub file_id: FileId,
    pub range: TextRange,
}

impl TrackedRange {
    /// The node of type `N` occupying exactly the range.
    pub fn node<N: AstNode>(&self, db: &RoverDb) -> Option<PsiNode<N>> {
        let root = db.rust_syntax(self.file_id)?;
        let element = root.covering_element(self.range);
        let node = element.as_node().cloned().or_else(|| element.parent())?;
        node.ancestors()
            .filter(|it| it.text_range() == self.range)
            .find_map(N::cast)
            .map(PsiNode::new)
    }

    /// Moves the range along with `edit` of the file `file_id`. The edit must not replace the
    /// text at the bounds of the range, but may insert text before the range and change
    /// whitespace around it and inside of it.
    fn follow(&mut self, file_id: FileId, edit: &TextEdit) {
        if file_id != self.file_id {
            return;
        }
        let range = self.range;
        let mut start = i64::from(u32::from(range.start()));
        let mut len = i64::from(u32::from(range.len()));
        for indel in edit {
            if indel.delete.end() <= range.start() {
                start += indel_delta(indel);
            } else if indel.delete.start() >= range.start()
                && indel.delete.start() < range.end()
                && indel.delete.end() <= range.end()
            {
                len += indel_delta(indel);
            }
        }
        self.range = TextRange::at(
            TextSize::new(u32::try_from(start).unwrap_or_default()),
            TextSize::new(u32::try_from(len).unwrap_or_default()),
        );
    }
}

fn indel_delta(indel: &Indel) -> i64 {
    i64::from(u32::from(TextSize::of(&indel.insert))) - i64::from(u32::from(indel.delete.len()))
}

/// Identifies a range of a [`Tracker`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct TrackedId(usize);

/// Applies the edits of an intention one after another, keeping the ranges of the code the
/// intention works with up to date, so that it can be found again in the new tree.
#[derive(Debug, Default)]
pub(super) struct Tracker {
    ranges: Vec<TrackedRange>,
}

impl Tracker {
    pub fn track(&mut self, file_id: FileId, range: TextRange) -> TrackedId {
        self.ranges.push(TrackedRange { file_id, range });
        TrackedId(self.ranges.len() - 1)
    }

    pub fn get(&self, id: TrackedId) -> TrackedRange {
        self.ranges[id.0]
    }

    fn commit(
        &mut self,
        ctx: &mut ActionContext<'_>,
        file_id: FileId,
        edit: TextEdit,
    ) -> Option<()> {
        if edit.is_empty() {
            return Some(());
        }
        let result = ctx
            .transaction
            .add_file_edit(file_id, edit.clone())
            .map_err(Into::into)
            .and_then(|()| ctx.commit());
        if let Err(error) = result {
            tracing::error!("cannot apply the edit of an intention: {error}");
            return None;
        }
        for range in &mut self.ranges {
            range.follow(file_id, &edit);
        }
        Some(())
    }

    /// Applies the insertions recorded by `editor` and tracks the range covering the inserted
    /// code.
    pub fn insert(
        &mut self,
        ctx: &mut ActionContext<'_>,
        editor: SyntaxEditor,
    ) -> Option<TrackedId> {
        let file_id = editor.root().file_id()?;
        let edit = match editor.finish() {
            Ok(edit) => edit.text_edit,
            Err(error) => {
                tracing::error!("cannot insert code: {error}");
                return None;
            }
        };
        let range = inserted_range(&edit)?;
        self.commit(ctx, file_id, edit)?;
        Some(self.track(file_id, range))
    }

    /// Puts the item on its own lines.
    pub fn separate_by_lines(
        &mut self,
        ctx: &mut ActionContext<'_>,
        item: TrackedId,
    ) -> Option<()> {
        const WHITESPACE: [char; 4] = [' ', '\t', '\n', '\r'];
        let TrackedRange { file_id, range } = self.get(item);
        let text = ctx.db.file_text(file_id)?;
        let before = text[..usize::from(range.start())].trim_end_matches(WHITESPACE);
        let after = text[usize::from(range.end())..].trim_start_matches(WHITESPACE);
        let before_range = TextRange::new(TextSize::of(before), range.start());
        let after_range = TextRange::new(range.end(), TextSize::of(&*text) - TextSize::of(after));
        let in_empty_braces = before.ends_with('{')
            && after.starts_with('}')
            && !text[before_range].contains('\n')
            && !text[after_range].contains('\n');
        if in_empty_braces {
            return Some(());
        }
        let mut indels = Vec::new();
        if !before.is_empty() && !text[before_range].contains('\n') {
            indels.push(Indel::replace(before_range, "\n".to_owned()));
        }
        indels.push(Indel::replace(after_range, "\n".to_owned()));
        let edit = TextEdit::from_indels(indels).ok()?;
        self.commit(ctx, file_id, edit)
    }

    /// Formats the whitespace around and inside of the range.
    pub fn format(&mut self, ctx: &mut ActionContext<'_>, id: TrackedId) -> Option<()> {
        let db = ctx.db;
        let TrackedRange { file_id, range } = self.get(id);
        let text = db.file_text(file_id)?;
        let settings = CodeStyleSettings::new(
            CommonCodeStyleSettings::default(),
            RsCodeStyleSettings::default(),
        );
        let model = RsFormattingModelBuilder.create_model(&db.rust_syntax(file_id)?, &settings);
        let edit = format_ranges(&*model, &text, &[range], settings.common_settings());
        self.commit(ctx, file_id, edit)
    }

    /// Imports the items `tys` refer to into the module of the node of type `N` at the range.
    pub fn import_types<N: AstNode>(
        &mut self,
        ctx: &mut ActionContext<'_>,
        id: TrackedId,
        tys: &[Ty],
    ) -> Option<()> {
        let db = ctx.db;
        let TrackedRange { file_id, .. } = self.get(id);
        let node = self.get(id).node::<N>(db)?;
        let mut editor = SyntaxEditor::new(db.rust_syntax(file_id)?);
        RsImportHelper::import_type_references_from_tys(
            db,
            &node,
            tys,
            true,
            true,
            &mut |candidate| candidate.import(db, &mut editor, &node),
        );
        let edit = match editor.finish() {
            Ok(edit) => edit.text_edit,
            Err(error) => {
                tracing::error!("cannot import types: {error}");
                return None;
            }
        };
        self.commit(ctx, file_id, edit)
    }
}

/// The range covering all text inserted by `edit`, in the text after the edit.
fn inserted_range(edit: &TextEdit) -> Option<TextRange> {
    let mut shift = 0i64;
    let mut result: Option<TextRange> = None;
    for indel in edit {
        if !indel.insert.is_empty() {
            let start = i64::from(u32::from(indel.delete.start())) + shift;
            let range = TextRange::at(
                TextSize::new(u32::try_from(start).ok()?),
                TextSize::of(&indel.insert),
            );
            result = Some(result.map_or(range, |it| it.cover(range)));
        }
        shift += indel_delta(indel);
    }
    result
}

/// Moves the caret of the editor in `ctx` to `offset` of `element` if it is in the edited file,
/// IntelliJ's `navigate` to a created element.
pub(super) fn navigate_to(ctx: &mut ActionContext<'_>, tracked: TrackedRange, offset: TextSize) {
    if let Some(editor) = ctx.editor.as_deref_mut()
        && editor.file_id() == tracked.file_id
    {
        editor.move_caret_to_offset(offset);
    }
}
