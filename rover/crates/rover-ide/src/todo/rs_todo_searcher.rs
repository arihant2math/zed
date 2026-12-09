//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/todo/RsTodoSearcher.kt

use rover_base::ids::FileId;
use rover_base::text::TextRange;
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::{RsMacroCallExt, RsReferenceElementBase};
use rover_core::psi::rs_file::RsFile;
use rover_core::psi::rs_recursive_visitor::RsRecursiveVisitor;
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind::SEMICOLON;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsMacroCall;
use rover_syntax::red::SyntaxElement;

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

/// Finds calls of the `todo` macro as TODO items.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct RsTodoSearcher;

impl RsTodoSearcher {
    /// Reports every call of the `todo` macro in the file if the search is for TODO items. `consumer`
    /// returns `false` to stop the search.
    pub fn process_query(
        &self,
        db: &RoverDb,
        query_parameters: &IndexPatternSearchParameters<'_>,
        todo_cache_manager: &dyn TodoCacheManager,
        consumer: &mut dyn FnMut(&dyn IndexPatternOccurrence) -> bool,
    ) {
        let found;
        let pattern = match query_parameters.pattern {
            Some(pattern) if !pattern.is_todo_pattern() => return,
            Some(pattern) => pattern,
            None => {
                let Some(provider) = query_parameters.pattern_provider else {
                    return;
                };
                found = provider
                    .index_patterns()
                    .into_iter()
                    .find(IndexPattern::is_todo_pattern);
                let Some(pattern) = &found else {
                    return;
                };
                pattern
            }
        };
        self.process_file(db, query_parameters, pattern, todo_cache_manager, consumer);
    }

    fn process_file(
        &self,
        db: &RoverDb,
        query_parameters: &IndexPatternSearchParameters<'_>,
        pattern: &IndexPattern,
        todo_cache_manager: &dyn TodoCacheManager,
        consumer: &mut dyn FnMut(&dyn IndexPatternOccurrence) -> bool,
    ) {
        let file = query_parameters.file;
        let Some(file_id) = file.file_id() else {
            return;
        };
        let count = match query_parameters.pattern_provider {
            Some(provider) => todo_cache_manager.todo_count_for_provider(db, file_id, provider),
            None => todo_cache_manager.todo_count_for_pattern(db, file_id, pattern),
        };
        if count == 0 {
            return;
        }

        let mut visitor = TodoCallVisitor {
            db,
            file,
            pattern,
            consumer,
            stopped: false,
        };
        visitor.visit_element(&SyntaxElement::Node(file.syntax_node(db).syntax().clone()));
    }
}

struct TodoCallVisitor<'a> {
    db: &'a RoverDb,
    file: &'a RsFile,
    pattern: &'a IndexPattern,
    consumer: &'a mut dyn FnMut(&dyn IndexPatternOccurrence) -> bool,
    stopped: bool,
}

impl TodoCallVisitor<'_> {
    fn visit_macro_call(&mut self, call: &PsiNode<RsMacroCall>) {
        if call.macro_name(self.db) != "todo" {
            return;
        }
        let Some(start) = call
            .path(self.db)
            .and_then(|path| path.reference_name_element(self.db))
            .map(|it| it.text_range().start())
        else {
            return;
        };
        let end = call
            .syntax(self.db)
            .children_with_tokens()
            .find(|it| it.kind() == SEMICOLON.raw())
            .map_or_else(|| call.text_range().end(), |it| it.text_range().start());
        let occurrence = RsTodoOccurrence {
            file: self.file.clone(),
            text_range: TextRange::new(start, end),
            pattern: self.pattern.clone(),
        };
        if !(self.consumer)(&occurrence) {
            self.stopped = true;
        }
    }
}

impl RsRecursiveVisitor for TodoCallVisitor<'_> {
    fn visit_element(&mut self, element: &SyntaxElement) {
        if self.stopped {
            return;
        }
        self.visit_children(element);
        if self.stopped {
            return;
        }
        if let SyntaxElement::Node(node) = element
            && let Some(call) = RsMacroCall::cast(node.clone())
        {
            self.visit_macro_call(&PsiNode::new(call));
        }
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
