//! The diagnostics published for a document, kept at the ranges of the current text while the
//! document is edited: after an edit, the diagnostics of the edited items are published with
//! them before the whole document is checked again.

use std::sync::Arc;

use lsp_types as lsp;
use rover_base::text::{LineIndex, TextRange, TextSize};

use crate::convert;

/// A diagnostic and its range in the text of the document.
pub(crate) type RangedDiagnostic = (TextRange, lsp::Diagnostic);

/// The diagnostics last published for a whole document and the ranges edited since.
#[derive(Clone)]
pub(crate) struct PublishedDiagnostics {
    /// The diagnostics an edit did not touch, at their ranges in the current text.
    diagnostics: Arc<Vec<RangedDiagnostic>>,
    /// The ranges of the current text edited since the diagnostics were computed, sorted and
    /// disjoint.
    edited: Vec<TextRange>,
}

impl PublishedDiagnostics {
    pub(crate) fn new(diagnostics: Vec<RangedDiagnostic>) -> PublishedDiagnostics {
        PublishedDiagnostics {
            diagnostics: Arc::new(diagnostics),
            edited: Vec::new(),
        }
    }

    pub(crate) fn edited(&self) -> &[TextRange] {
        &self.edited
    }

    /// Follows the replacement of `deleted` with a text of length `inserted`: drops the
    /// diagnostics it touches and moves the others.
    pub(crate) fn edit(&mut self, deleted: TextRange, inserted: TextSize) {
        let diagnostics = self
            .diagnostics
            .iter()
            .filter_map(|(range, diagnostic)| {
                Some((relocate(*range, deleted, inserted)?, diagnostic.clone()))
            })
            .collect();
        self.diagnostics = Arc::new(diagnostics);

        let moved = |offset: TextSize, inside: TextSize| {
            if offset <= deleted.start() {
                offset
            } else if offset >= deleted.end() {
                offset - deleted.end() + deleted.start() + inserted
            } else {
                inside
            }
        };
        let mut edited: Vec<TextRange> = self
            .edited
            .iter()
            .map(|range| {
                TextRange::new(
                    moved(range.start(), deleted.start()),
                    moved(range.end(), deleted.start() + inserted),
                )
            })
            .collect();
        edited.push(TextRange::at(deleted.start(), inserted));
        edited.sort_by_key(|range| range.start());
        let mut merged: Vec<TextRange> = Vec::with_capacity(edited.len());
        for range in edited {
            match merged.last_mut() {
                Some(last) if range.start() <= last.end() => *last = last.cover(range),
                _ => merged.push(range),
            }
        }
        self.edited = merged;
    }

    /// The diagnostics of the document once the items of `checked` ranges are checked again
    /// and have the diagnostics `fresh`: the published ones outside these items and `fresh`,
    /// at the ranges of the current text, whose line index is `line_index`.
    pub(crate) fn merge(
        &self,
        line_index: &LineIndex,
        checked: &[TextRange],
        fresh: Vec<RangedDiagnostic>,
    ) -> Vec<RangedDiagnostic> {
        let mut diagnostics: Vec<RangedDiagnostic> = self
            .diagnostics
            .iter()
            .filter(|(range, _)| !checked.iter().any(|it| it.contains_range(*range)))
            .map(|(range, diagnostic)| {
                let diagnostic = lsp::Diagnostic {
                    range: convert::range(line_index, *range),
                    ..diagnostic.clone()
                };
                (*range, diagnostic)
            })
            .collect();
        diagnostics.extend(fresh);
        diagnostics
    }
}

/// The range of the text after replacing `deleted` with a text of length `inserted` that holds
/// the text of `range`: `range` itself before the change, moved after it, grown or shrunk if it
/// strictly contains the change, `None` if the change touches `range` otherwise.
fn relocate(range: TextRange, deleted: TextRange, inserted: TextSize) -> Option<TextRange> {
    if range.end() < deleted.start() {
        Some(range)
    } else if range.start() > deleted.end() {
        Some(TextRange::new(
            range.start() - deleted.end() + deleted.start() + inserted,
            range.end() - deleted.end() + deleted.start() + inserted,
        ))
    } else if range.start() < deleted.start() && deleted.end() < range.end() {
        Some(TextRange::new(
            range.start(),
            range.end() - deleted.end() + deleted.start() + inserted,
        ))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn range(start: u32, end: u32) -> TextRange {
        TextRange::new(TextSize::new(start), TextSize::new(end))
    }

    fn diagnostic(message: &str) -> lsp::Diagnostic {
        lsp::Diagnostic {
            message: message.to_owned(),
            ..lsp::Diagnostic::default()
        }
    }

    fn published(diagnostics: &PublishedDiagnostics) -> Vec<(TextRange, &str)> {
        diagnostics
            .diagnostics
            .iter()
            .map(|(range, diagnostic)| (*range, diagnostic.message.as_str()))
            .collect()
    }

    #[test]
    fn edits_move_untouched_diagnostics() {
        let mut diagnostics = PublishedDiagnostics::new(vec![
            (range(0, 5), diagnostic("before")),
            (range(9, 11), diagnostic("touched")),
            (range(20, 30), diagnostic("after")),
            (range(6, 40), diagnostic("around")),
        ]);
        diagnostics.edit(range(10, 11), TextSize::new(3));
        assert_eq!(
            published(&diagnostics),
            [
                (range(0, 5), "before"),
                (range(22, 32), "after"),
                (range(6, 42), "around"),
            ]
        );
        assert_eq!(diagnostics.edited(), [range(10, 13)]);

        diagnostics.edit(range(2, 2), TextSize::new(1));
        assert_eq!(diagnostics.edited(), [range(2, 3), range(11, 14)]);
        diagnostics.edit(range(12, 20), TextSize::new(0));
        assert_eq!(diagnostics.edited(), [range(2, 3), range(11, 12)]);
        diagnostics.edit(range(3, 11), TextSize::new(0));
        assert_eq!(diagnostics.edited(), [range(2, 4)]);
    }

    #[test]
    fn merging_replaces_the_diagnostics_of_checked_items() {
        let diagnostics = PublishedDiagnostics::new(vec![
            (range(0, 5), diagnostic("kept")),
            (range(12, 14), diagnostic("replaced")),
            (range(8, 30), diagnostic("enclosing")),
        ]);
        let line_index = LineIndex::new(&"x".repeat(40));
        let merged = diagnostics.merge(
            &line_index,
            &[range(10, 20)],
            vec![(range(15, 16), diagnostic("fresh"))],
        );
        let messages: Vec<&str> = merged.iter().map(|(_, it)| it.message.as_str()).collect();
        assert_eq!(messages, ["kept", "enclosing", "fresh"]);
        assert_eq!(merged[1].1.range.start.character, 8);
    }
}
