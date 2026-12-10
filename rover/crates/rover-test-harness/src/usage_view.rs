//! `CodeInsightTestFixture.getUsageViewTreeTextRepresentation`: the tree of the usage view
//! of find usages, grouped by usage type and file, rendered one node per line.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use rover_base::text::{LineIndex, TextSize};
use rover_base::vfs::VfsPath;

use crate::fixture::TestFixture;
use crate::hooks::{FoundUsage, UsageViewContent, expect_hook};

/// The display name of the default find usages scope, `GlobalSearchScope.projectScope`.
const PROJECT_FILES_SCOPE: &str = "Project Files";

/// `UsageType.UNCLASSIFIED`, the group of usages no usage type provider classifies.
const UNCLASSIFIED: &str = "Unclassified";

/// A usage node: the usages of one line, merged as with `UsageViewSettings.isFilterDuplicatedLine`.
#[derive(Debug)]
struct UsageLine {
    line: u32,
    text: String,
}

/// A `FileGroupingRule` group.
#[derive(Debug)]
struct FileGroup {
    name: String,
    lines: BTreeMap<u32, UsageLine>,
}

impl TestFixture {
    /// `myFixture.getUsageViewTreeTextRepresentation(element)` for the named element at
    /// `offset`, with the usage view grouping by usage type only (besides files).
    #[track_caller]
    pub fn usage_view_tree_text_representation(&self, offset: TextSize) -> String {
        let content = expect_hook(self.hooks().usage_view(
            self.db(),
            self.file_id(),
            offset,
            self.config().follow_macro_expansions,
            None,
        ));
        self.render_usage_view(&content)
    }

    fn render_usage_view(&self, content: &UsageViewContent) -> String {
        let mut by_type: BTreeMap<&str, BTreeMap<(String, VfsPath), FileGroup>> = BTreeMap::new();
        for usage in &content.usages {
            let usage_type = usage.usage_type.as_deref().unwrap_or(UNCLASSIFIED);
            let (name, line) = self.usage_line(usage);
            let group = by_type
                .entry(usage_type)
                .or_default()
                .entry((name.to_lowercase(), usage.file.clone()))
                .or_insert_with(|| FileGroup {
                    name,
                    lines: BTreeMap::new(),
                });
            group.lines.entry(line.line).or_insert(line);
        }

        let count = |files: &BTreeMap<(String, VfsPath), FileGroup>| -> usize {
            files.values().map(|it| it.lines.len()).sum()
        };
        let total: usize = by_type.values().map(count).sum();

        let mut out = String::new();
        let mut node = |depth: usize, text: &str| {
            let _ = writeln!(out, "{:depth$}{text}", "");
        };
        node(0, &format!("<root> ({total})"));
        node(1, &content.targets_node_text);
        for target in &content.targets {
            node(2, target);
        }
        node(1, &format!("Usages in {PROJECT_FILES_SCOPE} ({total})"));
        for (usage_type, files) in &by_type {
            node(2, &format!("{usage_type} ({})", count(files)));
            for file in files.values() {
                node(3, &format!("{} ({})", file.name, file.lines.len()));
                for line in file.lines.values() {
                    node(4, &format!("{}{}", line.line + 1, line.text));
                }
            }
        }
        out
    }

    /// The file name of `usage` and its line as `ChunkExtractor` shows it: the text of the line
    /// without its leading indentation.
    #[track_caller]
    fn usage_line(&self, usage: &FoundUsage) -> (String, UsageLine) {
        let text = self
            .vfs()
            .file_id(&usage.file)
            .and_then(|it| self.db().file_text(it))
            .unwrap_or_else(|| panic!("no text for the usage file {:?}", usage.file));
        let line = LineIndex::new(&text)
            .line_col(usage.offset)
            .unwrap_or_else(|| panic!("usage offset {:?} out of the file", usage.offset))
            .line;
        let line_text = text
            .split('\n')
            .nth(line as usize)
            .unwrap_or_default()
            .trim_end_matches('\r')
            .trim_start_matches([' ', '\t']);
        let name = usage.file.name().to_owned();
        (
            name,
            UsageLine {
                line,
                text: line_text.to_owned(),
            },
        )
    }
}
