//! The fold regions of a Rust console, the way `ConsoleViewImpl.updateFoldings` computes them
//! with the `ConsoleFolding` extensions when printed text is flushed to the console editor.

use rover_base::text::{TextRange, TextSize};
use rover_db::RoverDb;
use rover_ide::console::RsConsoleFolding;
use rover_test_harness::hooks::{ConsoleFold, HookResult};

/// The fold regions after `text` is printed to an empty console and flushed.
pub fn console_folds(db: &RoverDb, text: &str) -> HookResult<Vec<ConsoleFold>> {
    let folding = RsConsoleFolding;
    let lines = line_ranges(text);
    let line_text = |line: usize| &text[lines[line].0..lines[line].1];

    // The flush updates the foldings up to the line after the printed text, which is not
    // folded itself but closes the fold of the lines before it.
    let end_line = lines.len() - 1;
    let mut folds = Vec::new();
    let mut last_folded: Option<usize> = None;
    for line in 0..=end_line {
        let folded = line < end_line && folding.should_fold_line(db, line_text(line));
        match (last_folded, folded) {
            (None, true) => last_folded = Some(line),
            (Some(start_line), false) => {
                let fold_lines = (start_line..line)
                    .map(|it| line_text(it).to_owned())
                    .collect::<Vec<_>>();
                if let Some(placeholder) = folding.get_placeholder_text(db, &fold_lines) {
                    let mut start = lines[start_line].0;
                    if start > 0 && folding.should_be_attached_to_the_previous_line() {
                        start -= 1;
                    }
                    let end = text[..lines[line - 1].1]
                        .trim_end_matches([' ', '\t'])
                        .len();
                    if start < end {
                        folds.push(ConsoleFold {
                            placeholder,
                            range: TextRange::new(offset(start), offset(end)),
                        });
                    }
                }
                last_folded = None;
            }
            _ => {}
        }
    }
    Ok(folds)
}

/// The start and end offsets of the lines of `text`, without their line separators.
fn line_ranges(text: &str) -> Vec<(usize, usize)> {
    let mut lines = Vec::new();
    let mut start = 0;
    for (index, _) in text.match_indices('\n') {
        lines.push((start, index));
        start = index + 1;
    }
    lines.push((start, text.len()));
    lines
}

fn offset(offset: usize) -> TextSize {
    TextSize::try_from(offset).expect("invariant: console text fits in a TextSize")
}
