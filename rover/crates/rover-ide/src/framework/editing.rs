//! Text edits committed by quick fixes and intentions, and the ranges they move.

use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_syntax::text_edit::{Indel, TextEdit};

use crate::framework::action::ActionContext;

/// Applies `edit` to the file `file_id` and commits it. A failure is logged as a failure to
/// `action`, e.g. "insert an impl".
pub(crate) fn commit_edit(
    ctx: &mut ActionContext<'_>,
    file_id: FileId,
    edit: TextEdit,
    action: &str,
) -> Option<()> {
    if edit.is_empty() {
        return Some(());
    }
    let result = ctx
        .transaction
        .add_file_edit(file_id, edit)
        .map_err(Into::into)
        .and_then(|()| ctx.commit());
    if let Err(error) = result {
        tracing::error!("cannot {action}: {error}");
        return None;
    }
    Some(())
}

/// How much `indel` changes the length of the text.
pub(crate) fn indel_delta(indel: &Indel) -> i64 {
    i64::from(u32::from(TextSize::of(&indel.insert))) - i64::from(u32::from(indel.delete.len()))
}

/// Where `text` ends up after applying `edit`, if it is a part of the text inserted by `edit`.
pub(crate) fn inserted_range(edit: &TextEdit, text: &str) -> Option<TextRange> {
    let mut shift = 0i64;
    for indel in edit {
        if let Some(position) = indel.insert.find(text) {
            let start = i64::from(u32::from(indel.delete.start())) + shift + position as i64;
            return Some(TextRange::at(
                TextSize::new(u32::try_from(start).ok()?),
                TextSize::of(text),
            ));
        }
        shift += indel_delta(indel);
    }
    None
}

/// Where `range` ends up after applying `edit` which does not replace the text at its bounds,
/// but may insert text before the range and change whitespace around it and inside of it.
pub(crate) fn shift_range(edit: &TextEdit, range: TextRange) -> TextRange {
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
    TextRange::at(
        TextSize::new(u32::try_from(start).unwrap_or_default()),
        TextSize::new(u32::try_from(len).unwrap_or_default()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn range(start: u32, end: u32) -> TextRange {
        TextRange::new(TextSize::new(start), TextSize::new(end))
    }

    #[test]
    fn inserted_range_accounts_for_previous_indels() {
        let edit = TextEdit::from_indels(vec![
            Indel::insert(TextSize::new(0), "use a;\n"),
            Indel::insert(TextSize::new(10), "\nfn foo() {}"),
        ])
        .unwrap();
        assert_eq!(inserted_range(&edit, "fn foo() {}"), Some(range(18, 29)));
        assert_eq!(inserted_range(&edit, "fn bar() {}"), None);
    }

    #[test]
    fn shift_range_follows_edits() {
        let text = "fn a() {}\n\nfn   foo() {}\n";
        let edit = TextEdit::from_indels(vec![
            Indel::insert(TextSize::new(0), "use a;\n"),
            Indel::replace(range(13, 16), " "),
        ])
        .unwrap();
        assert_eq!(shift_range(&edit, range(11, 24)), range(18, 29));
        assert_eq!(edit.apply(text), "use a;\nfn a() {}\n\nfn foo() {}\n");
    }
}
