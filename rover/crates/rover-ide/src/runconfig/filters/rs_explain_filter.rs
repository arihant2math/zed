//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/runconfig/filters/RsExplainFilter.kt

use std::sync::LazyLock;

use regex::Regex;
use rover_db::RoverDb;

use super::{Filter, FilterResult};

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
        db: &RoverDb,
        line: &str,
        entire_length: usize,
    ) -> Option<FilterResult> {
        todo!()
    }
}
