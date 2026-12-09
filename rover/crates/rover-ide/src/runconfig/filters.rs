pub mod filter_utils;
pub use self::filter_utils::*;
pub mod regexp_file_link_filter;
pub use self::regexp_file_link_filter::*;
pub mod rs_backtrace_filter;
pub use self::rs_backtrace_filter::*;
pub mod rs_console_filter;
pub use self::rs_console_filter::*;
pub mod rs_dbg_filter;
pub use self::rs_dbg_filter::*;
pub mod rs_explain_filter;
pub use self::rs_explain_filter::*;
pub mod rs_panic_filter;
pub use self::rs_panic_filter::*;

use std::ops::Range;

use rover_base::vfs::VfsPath;
use rover_db::RoverDb;

/// A console output filter that finds hyperlinks and highlights in a line of output.
///
/// Offsets are byte offsets into the entire console text.
pub trait Filter: Send + Sync {
    /// `line` includes its line separator, `entire_length` is the length of the console text up to
    /// and including `line`.
    fn apply_filter(
        &self,
        db: &RoverDb,
        line: &str,
        entire_length: usize,
    ) -> Option<FilterResult>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilterResult {
    pub result_items: Vec<FilterResultItem>,
}

impl FilterResult {
    pub fn new(result_items: Vec<FilterResultItem>) -> FilterResult {
        FilterResult { result_items }
    }

    pub fn single(
        highlight_start_offset: usize,
        highlight_end_offset: usize,
        hyperlink_info: Option<HyperlinkInfo>,
        grayed_out_text: bool,
    ) -> FilterResult {
        FilterResult::new(vec![FilterResultItem::new(
            highlight_start_offset,
            highlight_end_offset,
            hyperlink_info,
            grayed_out_text,
        )])
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilterResultItem {
    pub highlight_start_offset: usize,
    pub highlight_end_offset: usize,
    pub hyperlink_info: Option<HyperlinkInfo>,
    /// The key of the text attributes to highlight the range with.
    pub highlight_attributes: Option<&'static str>,
    pub grayed_out_text: bool,
}

impl FilterResultItem {
    pub fn new(
        highlight_start_offset: usize,
        highlight_end_offset: usize,
        hyperlink_info: Option<HyperlinkInfo>,
        grayed_out_text: bool,
    ) -> FilterResultItem {
        FilterResultItem {
            highlight_start_offset,
            highlight_end_offset,
            hyperlink_info,
            highlight_attributes: None,
            grayed_out_text,
        }
    }

    pub fn with_attributes(
        highlight_start_offset: usize,
        highlight_end_offset: usize,
        hyperlink_info: Option<HyperlinkInfo>,
        highlight_attributes: &'static str,
    ) -> FilterResultItem {
        FilterResultItem {
            highlight_start_offset,
            highlight_end_offset,
            hyperlink_info,
            highlight_attributes: Some(highlight_attributes),
            grayed_out_text: false,
        }
    }

    pub fn highlight_range(&self) -> Range<usize> {
        self.highlight_start_offset..self.highlight_end_offset
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum HyperlinkInfo {
    /// Opens `file` at the zero-based `line` and `column`.
    OpenFile {
        file: VfsPath,
        line: u32,
        column: u32,
    },
    Browser {
        url: String,
    },
}
