//! Ported from intellij-rust: src/test/kotlin/org/rust/cargo/runconfig/filters/HighlightFilterTestBase.kt

use rover_db::RoverDb;
use rover_ide::runconfig::filters::{Filter, HyperlinkInfo};
use rover_test_harness::fixture::TestFixture;
use rover_test_harness::json_runner::MethodContext;

/// Runs `body` on a fixture with an empty `src/main.rs`, like `setUp`.
pub fn run(ctx: &MethodContext<'_>, body: impl Fn(&mut TestFixture)) {
    ctx.run(|fixture| {
        fixture.write_file("src/main.rs", "");
        body(fixture);
    });
}

#[track_caller]
pub fn check_no_highlights(db: &RoverDb, filter: &dyn Filter, text: &str) {
    let Some(result) = filter.apply_filter(db, text, text.len()) else {
        return;
    };
    assert!(
        result.result_items.is_empty(),
        "Expected zero highlights, got {:?}",
        result.result_items
    );
}

/// `checkHighlights(filter, code, before, after, lineIndex)`.
#[track_caller]
pub fn check_highlights_in_tree(
    fixture: &mut TestFixture,
    filter: &dyn Filter,
    code: &str,
    before: &str,
    after: &str,
    line_index: usize,
) {
    fixture.configure_by_file_tree(code);
    check_highlights(fixture.db(), filter, before, after, line_index);
}

#[track_caller]
pub fn check_highlights(
    db: &RoverDb,
    filter: &dyn Filter,
    before: &str,
    after: &str,
    line_index: usize,
) {
    let line = split_lines_keep_separators(before)[line_index];
    let Some(result) = filter.apply_filter(db, line, before.len()) else {
        panic!("No match in \"{}\"", line.escape_default());
    };
    let mut check_text = before.to_owned();
    let mut items = result.result_items;
    items.sort_by_key(|it| std::cmp::Reverse(it.highlight_end_offset));
    for item in &items {
        let range = item.highlight_range();
        let mut item_text = before[range.clone()].to_owned();
        if let Some(HyperlinkInfo::OpenFile { file, .. }) = &item.hyperlink_info {
            item_text = format!("{item_text} -> {}", file.name());
        }
        check_text.replace_range(range, &format!("[{item_text}]"));
    }
    let check_line = split_lines_keep_separators(&check_text)[line_index];
    assert_eq!(after, check_line);
}

/// `split("(?<=\n)".toRegex())`: the lines with their separators and the rest after the last one.
fn split_lines_keep_separators(text: &str) -> Vec<&str> {
    let mut lines: Vec<&str> = text.split_inclusive('\n').collect();
    if text.is_empty() || text.ends_with('\n') {
        lines.push("");
    }
    lines
}
