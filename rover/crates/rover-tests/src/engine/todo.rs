//! TODO items the way the platform finds them: `PsiTodoSearchHelper.findTodoItemsLight` runs the
//! `IndexPatternSearch` executors, `IndexPatternSearcher` over the comments of the file and
//! [`RsTodoSearcher`] over its `todo!` calls, the latter gated by the counts of the TODO index.

use regex::{Regex, RegexBuilder};
use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;
use rover_ide::todo::{
    IndexPattern, IndexPatternBuilder, IndexPatternProvider, IndexPatternSearchParameters,
    LexerBasedTodoIndexer, OccurrenceConsumer, RsTodoIndexPatternBuilder, RsTodoIndexer,
    RsTodoSearcher, TodoCacheManager,
};
use rover_syntax::lexer::Lexer;
use rover_test_harness::hooks::{HookError, HookResult, TodoItem};

/// The default patterns of `TodoConfiguration`.
struct DefaultTodoPatterns;

impl IndexPatternProvider for DefaultTodoPatterns {
    fn index_patterns(&self) -> Vec<IndexPattern> {
        [r"\btodo\b.*", r"\bfixme\b.*"]
            .into_iter()
            .map(|pattern| IndexPattern {
                pattern_string: pattern.to_owned(),
                case_sensitive: false,
            })
            .collect()
    }
}

/// `IndexPattern.getPattern`: `None` for an invalid pattern.
fn compile(pattern: &IndexPattern) -> Option<Regex> {
    compile_str(&pattern.pattern_string, pattern.case_sensitive)
}

/// `IndexPattern.getOptimizedIndexingPattern`: the pattern without leading and trailing `.*`.
fn compile_for_indexing(pattern: &IndexPattern) -> Option<Regex> {
    let mut string = pattern.pattern_string.as_str();
    string = string.strip_prefix(".*").unwrap_or(string);
    string = string.strip_suffix(".*").unwrap_or(string);
    compile_str(string, pattern.case_sensitive)
}

fn compile_str(pattern: &str, case_sensitive: bool) -> Option<Regex> {
    if pattern.trim().is_empty() {
        return None;
    }
    RegexBuilder::new(pattern)
        .case_insensitive(!case_sensitive)
        .build()
        .ok()
}

/// The TODO items of `file` for the patterns of the project.
pub fn todo_items(db: &RoverDb, file: FileId) -> HookResult<Vec<TodoItem>> {
    let rs_file = RsFile::from_file_id(db, file)
        .ok_or_else(|| HookError::Failed("not a Rust file".to_owned()))?;
    let text = db.file_text(file).unwrap_or_default();
    let configured = db.try_service::<dyn IndexPatternProvider + Send + Sync>();
    let provider: &dyn IndexPatternProvider = match &configured {
        Some(provider) => &**provider,
        None => &DefaultTodoPatterns,
    };
    let patterns = provider.index_patterns();

    let mut items = Vec::new();
    search_comments(&rs_file, &text, &patterns, &mut items);
    let parameters = IndexPatternSearchParameters {
        file: &rs_file,
        pattern: None,
        pattern_provider: Some(provider),
    };
    let index = TodoIndex {
        patterns: &patterns,
    };
    RsTodoSearcher.process_query(db, &parameters, &index, &mut |occurrence| {
        items.push(TodoItem {
            range: occurrence.text_range(),
            additional_ranges: Vec::new(),
        });
        true
    });
    let file_range = TextRange::all_of(&text);
    items.retain(|item| file_range.contains_range(item.range));
    Ok(items)
}

/// The TODO index: the number of TODO items of each pattern in a file, counted by
/// [`RsTodoIndexer`].
struct TodoIndex<'a> {
    patterns: &'a [IndexPattern],
}

impl TodoIndex<'_> {
    fn counts(&self, db: &RoverDb, file_id: FileId) -> Vec<usize> {
        let text = db.file_text(file_id).unwrap_or_default();
        let mut consumer = TodoCountingConsumer {
            patterns: self.patterns.iter().map(compile_for_indexing).collect(),
            counts: vec![0; self.patterns.len()],
        };
        {
            let mut lexer = RsTodoIndexer.create_lexer(&mut consumer);
            lexer.start_text(&text);
            while lexer.token_type().is_some() {
                lexer.advance();
            }
        }
        consumer.counts
    }
}

impl TodoCacheManager for TodoIndex<'_> {
    fn todo_count_for_provider(
        &self,
        db: &RoverDb,
        file_id: FileId,
        pattern_provider: &dyn IndexPatternProvider,
    ) -> usize {
        let counts = self.counts(db, file_id);
        let requested = pattern_provider.index_patterns();
        self.patterns
            .iter()
            .zip(counts)
            .filter(|(pattern, _)| requested.contains(pattern))
            .map(|(_, count)| count)
            .sum()
    }

    fn todo_count_for_pattern(
        &self,
        db: &RoverDb,
        file_id: FileId,
        pattern: &IndexPattern,
    ) -> usize {
        self.patterns
            .iter()
            .zip(self.counts(db, file_id))
            .filter(|(it, _)| *it == pattern)
            .map(|(_, count)| count)
            .sum()
    }
}

struct TodoCountingConsumer {
    patterns: Vec<Option<Regex>>,
    counts: Vec<usize>,
}

impl OccurrenceConsumer for TodoCountingConsumer {
    fn add_occurrence(&mut self, _text: &str, _start: usize, _end: usize, _mask: u32) {}

    fn inc_todo_occurrences(&mut self, token_text: &str) {
        for (pattern, count) in self.patterns.iter().zip(&mut self.counts) {
            if let Some(pattern) = pattern {
                *count += pattern
                    .find_iter(token_text)
                    .filter(|it| !it.is_empty())
                    .count();
            }
        }
    }
}

/// The text of a comment without its delimiters.
#[derive(Debug, Clone, Copy)]
struct CommentRange {
    start: usize,
    end: usize,
    allowed_continuation_prefix_chars: &'static str,
}

/// `IndexPatternSearcher.executeImpl` with multi-line TODOs over the whole file.
fn search_comments(
    file: &RsFile,
    text: &str,
    patterns: &[IndexPattern],
    items: &mut Vec<TodoItem>,
) {
    let comments = find_comments(file, text);
    let compiled: Vec<Option<Regex>> = patterns.iter().map(compile).collect();
    let mut matches = Vec::new();
    for comment_num in 0..comments.len() {
        matches.clear();
        for pattern in compiled.iter().rev().flatten() {
            collect_pattern_matches(
                text,
                pattern,
                &compiled,
                &comments,
                comment_num,
                &mut matches,
                items,
            );
        }
    }
}

/// `IndexPatternSearcher.findComments` with the lexer and comment tokens of
/// [`RsTodoIndexPatternBuilder`].
fn find_comments(file: &RsFile, text: &str) -> Vec<CommentRange> {
    let builder = RsTodoIndexPatternBuilder;
    let (Some(mut lexer), Some(comment_tokens)) = (
        builder.indexing_lexer(file, text),
        builder.comment_token_set(file),
    ) else {
        return Vec::new();
    };
    let mut comments = Vec::new();
    while let Some(token_type) = lexer.token_type() {
        if comment_tokens.contains(token_type.raw()) {
            let start = lexer.token_start() + builder.comment_start_delta(Some(token_type));
            let end = lexer
                .token_end()
                .saturating_sub(builder.comment_end_delta(Some(token_type)))
                .max(start);
            comments.push(CommentRange {
                start,
                end,
                allowed_continuation_prefix_chars: builder
                    .chars_allowed_in_continuation_prefix(token_type),
            });
        }
        lexer.advance();
    }
    comments
}

/// `IndexPatternSearcher.collectPatternMatches`: the matches of `pattern` in the comment
/// `comment_num` that start where no other pattern matched.
fn collect_pattern_matches(
    text: &str,
    pattern: &Regex,
    all_patterns: &[Option<Regex>],
    comments: &[CommentRange],
    comment_num: usize,
    matches: &mut Vec<usize>,
    items: &mut Vec<TodoItem>,
) {
    let comment = comments[comment_num];
    for found in pattern.find_iter(&text[comment.start..comment.end]) {
        if found.is_empty() {
            continue;
        }
        let start = comment.start + found.start();
        let end = comment.start + found.end();
        if matches.contains(&start) {
            continue;
        }
        matches.push(start);
        let additional_ranges = find_continuation(start, text, all_patterns, comments, comment_num);
        items.push(TodoItem {
            range: range(start, end),
            additional_ranges,
        });
    }
}

/// `IndexPatternSearcher.findContinuation`: the following lines of the comments that continue
/// the TODO starting at `main_start`, the lines indented deeper than the TODO text which match
/// no pattern.
fn find_continuation(
    main_start: usize,
    text: &str,
    all_patterns: &[Option<Regex>],
    comments: &[CommentRange],
    mut comment_num: usize,
) -> Vec<TextRange> {
    let mut comment = comments[comment_num];
    let mut line_start = text[..main_start].rfind('\n').map_or(0, |it| it + 1);
    let mut line_end = line_end_from(text, main_start);
    let offset_in_line = column(text, line_start, main_start);
    let max_comment_start_in_line = column(text, line_start, comment.start);
    let mut result = Vec::new();
    while line_end < text.len() {
        line_start = line_end + 1;
        line_end = line_end_from(text, line_start);
        let Some(ref_offset) = offset_at_column(text, line_start, line_end, offset_in_line) else {
            break;
        };
        let continuation_start = text[ref_offset..line_end]
            .find(|c: char| !is_whitespace(c))
            .map_or(line_end, |it| ref_offset + it);
        if continuation_start == ref_offset || continuation_start >= line_end {
            break;
        }
        if continuation_start >= comment.end {
            comment_num += 1;
            let Some(next) = comments.get(comment_num) else {
                break;
            };
            comment = *next;
            if continuation_start < comment.start || continuation_start >= comment.end {
                break;
            }
        }
        if column(text, line_start, comment.start) > max_comment_start_in_line {
            break;
        }
        let prefix = &text[comment.start.max(line_start)..continuation_start];
        let allowed = comment.allowed_continuation_prefix_chars;
        if !prefix
            .chars()
            .all(|c| is_whitespace(c) || allowed.contains(c))
        {
            break;
        }
        let end = continuation_start
            + text[continuation_start..line_end.min(comment.end)]
                .trim_end_matches(is_whitespace)
                .len();
        let continuation = &text[continuation_start..end];
        if all_patterns
            .iter()
            .flatten()
            .any(|it| it.is_match(continuation))
        {
            break;
        }
        result.push(range(continuation_start, end));
    }
    result
}

fn is_whitespace(c: char) -> bool {
    c == ' ' || c == '\t'
}

fn line_end_from(text: &str, offset: usize) -> usize {
    text[offset..]
        .find('\n')
        .map_or(text.len(), |it| offset + it)
}

/// The number of UTF-16 code units from `line_start` to `offset`, zero if `offset` precedes it.
fn column(text: &str, line_start: usize, offset: usize) -> usize {
    if offset <= line_start {
        return 0;
    }
    text[line_start..offset].encode_utf16().count()
}

/// The offset at the UTF-16 `column` of the line `line_start..line_end`, `None` if the line is
/// shorter.
fn offset_at_column(
    text: &str,
    line_start: usize,
    line_end: usize,
    column: usize,
) -> Option<usize> {
    let mut units = 0;
    for (index, c) in text[line_start..line_end].char_indices() {
        if units >= column {
            return Some(line_start + index);
        }
        units += c.len_utf16();
    }
    (units >= column).then_some(line_end)
}

fn range(start: usize, end: usize) -> TextRange {
    let offset = |it: usize| TextSize::try_from(it).expect("invariant: a file offset fits in u32");
    TextRange::new(offset(start), offset(end))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use rover_test_harness::harness::TodoItemsTestCase;

    use crate::engine::RoverEngine;

    fn check(markup: &str) {
        TodoItemsTestCase::new()
            .hooks(Arc::new(RoverEngine::new()))
            .test_todos(markup, "rs");
    }

    #[test]
    fn continuation_stops_at_another_todo() {
        check("/* [TODO first]\n    [second]\n   [FIXME third]\n    [fourth]*/\n");
    }

    #[test]
    fn continuation_needs_deeper_indentation() {
        check("    // [todo first]\n  //   second\n");
    }

    #[test]
    fn continuation_across_line_comments() {
        check("// [TODO first]\n//  [second]\n//   [third]\nfn main() {}\n");
    }

    #[test]
    fn continuation_prefix_of_block_comment() {
        check("/*\n * [TODO first]\n *   [second]\n x   third\n */\n");
    }

    #[test]
    fn todo_word_must_be_whole() {
        check("// todos are fine\nfn main() { [todo!()] }\n");
    }

    #[test]
    #[should_panic(expected = "texts differ")]
    fn missing_todo_fails() {
        check("// TODO first\n");
    }
}
