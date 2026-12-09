//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/todo/RsTodoSearcher.kt

use rover_base::ids::FileId;
use rover_base::text::TextRange;
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;

/// A pattern the TODO indexer searches for, IntelliJ's `IndexPattern`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct IndexPattern {
    pub pattern_string: String,
    pub case_sensitive: bool,
}

/// The configured set of index patterns, IntelliJ's `IndexPatternProvider`.
pub trait IndexPatternProvider {
    fn index_patterns(&self) -> Vec<IndexPattern>;
}

/// A match of an [`IndexPattern`] in a file.
pub trait IndexPatternOccurrence {
    fn file(&self) -> &RsFile;

    fn text_range(&self) -> TextRange;

    fn pattern(&self) -> &IndexPattern;
}

/// The parameters of an index pattern search, IntelliJ's `IndexPatternSearch.SearchParameters`.
#[derive(Clone, Copy)]
pub struct IndexPatternSearchParameters<'a> {
    pub file: &'a RsFile,
    pub pattern: Option<&'a IndexPattern>,
    pub pattern_provider: Option<&'a dyn IndexPatternProvider>,
}

/// The per-file counts of TODO items kept by the TODO index, IntelliJ's `TodoCacheManager`.
pub trait TodoCacheManager {
    fn todo_count_for_provider(
        &self,
        db: &RoverDb,
        file_id: FileId,
        pattern_provider: &dyn IndexPatternProvider,
    ) -> usize;

    fn todo_count_for_pattern(
        &self,
        db: &RoverDb,
        file_id: FileId,
        pattern: &IndexPattern,
    ) -> usize;
}

/// Finds `todo!()` macro calls as TODO items.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct RsTodoSearcher;

impl RsTodoSearcher {
    /// Reports every `todo!` call of the file if the search is for TODO items. `consumer`
    /// returns `false` to stop the search.
    pub fn process_query(
        &self,
        db: &RoverDb,
        query_parameters: &IndexPatternSearchParameters<'_>,
        todo_cache_manager: &dyn TodoCacheManager,
        consumer: &mut dyn FnMut(&dyn IndexPatternOccurrence) -> bool,
    ) {
        todo!()
    }
}

pub trait RsTodoSearcherExt {
    /// Whether the pattern is used to find TODOs, checked without any real computation.
    fn is_todo_pattern(&self) -> bool;
}

impl RsTodoSearcherExt for IndexPattern {
    fn is_todo_pattern(&self) -> bool {
        self.pattern_string.to_lowercase().contains("todo")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsTodoOccurrence {
    pub file: RsFile,
    pub text_range: TextRange,
    pub pattern: IndexPattern,
}

impl IndexPatternOccurrence for RsTodoOccurrence {
    fn file(&self) -> &RsFile {
        &self.file
    }

    fn text_range(&self) -> TextRange {
        self.text_range
    }

    fn pattern(&self) -> &IndexPattern {
        &self.pattern
    }
}
