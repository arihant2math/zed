//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/runconfig/filters/RsExplainFilter.kt

use std::sync::LazyLock;

use regex::Regex;
use rover_base::constants::ERROR_INDEX_URL;
use rover_db::RoverDb;

use super::{Filter, FilterResult, HyperlinkInfo};

static PATTERNS: LazyLock<[Regex; 2]> = LazyLock::new(|| {
    [
        Regex::new(r"--explain E(\d{4})").expect("invariant: valid regex"),
        Regex::new(r"(error|warning)\[E(\d{4})]").expect("invariant: valid regex"),
    ]
});

/// Filters output for `--explain Exxxx` (or other similar patterns) and links
/// to the relevant documentation.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsExplainFilter;

impl Filter for RsExplainFilter {
    fn apply_filter(
        &self,
        _db: &RoverDb,
        line: &str,
        entire_length: usize,
    ) -> Option<FilterResult> {
        let captures = PATTERNS.iter().find_map(|it| it.captures(line))?;
        let whole = captures.get(0)?;

        let (offset, length, code) = if captures.len() == 2 {
            (0, whole.len(), captures.get(1)?.as_str())
        } else {
            let code = captures.get(2)?.as_str();
            (captures.get(1)?.len(), code.len() + 3, code)
        };
        let info = HyperlinkInfo::Browser {
            url: format!("{ERROR_INDEX_URL}#E{code}"),
        };

        let start_offset = entire_length.saturating_sub(line.len()) + whole.start() + offset;
        Some(FilterResult::single(
            start_offset,
            start_offset + length,
            Some(info),
            false,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_error_codes() {
        let db = RoverDb::default();
        let line = "error[E0382]: borrow of moved value\n";
        let result = RsExplainFilter.apply_filter(&db, line, 100 + line.len());
        let item = &result.expect("a result").result_items[0];
        assert_eq!(item.highlight_range(), 105..112);
        assert_eq!(
            item.hyperlink_info,
            Some(HyperlinkInfo::Browser {
                url: format!("{ERROR_INDEX_URL}#E0382")
            })
        );

        let line = "For more information about this error, try `rustc --explain E0599`.";
        let result = RsExplainFilter.apply_filter(&db, line, line.len());
        let item = &result.expect("a result").result_items[0];
        assert_eq!(&line[item.highlight_range()], "--explain E0599");
    }
}
