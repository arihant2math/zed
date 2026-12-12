//! Completion of the console input.

use std::{cell::RefCell, iter::Peekable, ops::Range, rc::Rc, str::Chars};

use anyhow::Result;
use editor::{CompletionProvider, Editor};
use gpui::{Entity, Task, WeakEntity};
use language::{Buffer, BufferSnapshot, CharScopeContext, CodeLabel, point_from_lsp, point_to_lsp};
use lsp::{CompletionItem, CompletionTextEdit, Documentation, InsertTextFormat};
use project::{
    Completion, CompletionDisplayOptions, CompletionResponse, CompletionSource,
    lsp_store::CompletionDocumentation,
};
use text::{Bias, ToOffset as _, ToPointUtf16 as _};
use ui::prelude::*;

use super::RustReplPanel;
use crate::protocol::ConsoleComplete;

/// Completes the console input with `rover/console/complete`, in the context of the commands
/// executed so far.
pub(super) struct ReplCompletionProvider(pub(super) WeakEntity<RustReplPanel>);

impl CompletionProvider for ReplCompletionProvider {
    fn completions(
        &self,
        buffer: &Entity<Buffer>,
        buffer_position: text::Anchor,
        _: editor::CompletionContext,
        _: &mut Window,
        cx: &mut Context<Editor>,
    ) -> Task<Result<Vec<CompletionResponse>>> {
        let snapshot = buffer.read(cx).snapshot();
        let position = point_to_lsp(buffer_position.to_point_utf16(&snapshot));
        let Some((client, params)) = self
            .0
            .read_with(cx, |panel, _| {
                panel.completion_params(snapshot.text(), position)
            })
            .ok()
            .flatten()
        else {
            return Task::ready(Ok(Vec::new()));
        };
        let request = client.request::<ConsoleComplete>(params, cx);
        cx.background_spawn(async move {
            let list = request.await?;
            let word_range = word_range_before(&snapshot, buffer_position);
            let completions = list
                .items
                .into_iter()
                .map(|item| completion_from_lsp(item, &snapshot, &word_range))
                .collect();
            Ok(vec![CompletionResponse {
                completions,
                display_options: CompletionDisplayOptions::default(),
                is_incomplete: list.is_incomplete,
            }])
        })
    }

    fn resolve_completions(
        &self,
        _: Entity<Buffer>,
        _: Vec<usize>,
        _: Rc<RefCell<Box<[Completion]>>>,
        _: &mut Context<Editor>,
    ) -> Task<Result<bool>> {
        Task::ready(Ok(false))
    }

    fn is_completion_trigger(
        &self,
        buffer: &Entity<Buffer>,
        position: language::Anchor,
        text: &str,
        trigger_in_words: bool,
        cx: &mut Context<Editor>,
    ) -> bool {
        let Some(char) = text.chars().last() else {
            return false;
        };
        if matches!(char, '.' | ':') {
            return true;
        }
        let classifier = buffer
            .read(cx)
            .snapshot()
            .char_classifier_at(position)
            .scope_context(Some(CharScopeContext::Completion));
        trigger_in_words && classifier.is_word(char)
    }
}

/// The identifier that ends at `position`, replaced by completions without a text edit.
fn word_range_before(snapshot: &BufferSnapshot, position: text::Anchor) -> Range<text::Anchor> {
    let end = position.to_offset(snapshot);
    let word_len: usize = snapshot
        .reversed_chars_at(end)
        .take_while(|c| c.is_alphanumeric() || *c == '_')
        .map(char::len_utf8)
        .sum();
    snapshot.anchor_before(end - word_len)..snapshot.anchor_after(end)
}

fn completion_from_lsp(
    item: CompletionItem,
    snapshot: &BufferSnapshot,
    word_range: &Range<text::Anchor>,
) -> Completion {
    let to_anchors = |range: lsp::Range| {
        let start = snapshot.clip_point_utf16(point_from_lsp(range.start), Bias::Left);
        let end = snapshot.clip_point_utf16(point_from_lsp(range.end), Bias::Left);
        snapshot.anchor_before(start)..snapshot.anchor_after(end)
    };
    let (replace_range, new_text) = match item.text_edit {
        Some(CompletionTextEdit::Edit(edit)) => (to_anchors(edit.range), edit.new_text),
        Some(CompletionTextEdit::InsertAndReplace(edit)) => {
            (to_anchors(edit.replace), edit.new_text)
        }
        None => (
            word_range.clone(),
            item.insert_text.unwrap_or_else(|| item.label.clone()),
        ),
    };
    let new_text = if item.insert_text_format == Some(InsertTextFormat::SNIPPET) {
        snippet_text(&new_text)
    } else {
        new_text
    };
    let documentation = match (item.detail, item.documentation) {
        (_, Some(Documentation::MarkupContent(markup)))
            if markup.kind == lsp::MarkupKind::Markdown =>
        {
            Some(CompletionDocumentation::MultiLineMarkdown(
                markup.value.into(),
            ))
        }
        (_, Some(Documentation::MarkupContent(markup))) => Some(
            CompletionDocumentation::MultiLinePlainText(markup.value.into()),
        ),
        (_, Some(Documentation::String(text))) => {
            Some(CompletionDocumentation::MultiLinePlainText(text.into()))
        }
        (Some(detail), None) => Some(CompletionDocumentation::SingleLine(detail.into())),
        (None, None) => None,
    };
    Completion {
        replace_range,
        new_text,
        label: CodeLabel::plain(item.label, item.filter_text.as_deref()),
        documentation,
        source: CompletionSource::Custom,
        icon_path: None,
        icon_color: None,
        match_start: None,
        snippet_deduplication_key: None,
        insert_text_mode: None,
        confirm: None,
        group: None,
    }
}

/// The text a snippet inserts, with its placeholders filled with their defaults.
pub fn snippet_text(snippet: &str) -> String {
    let mut text = String::with_capacity(snippet.len());
    expand_snippet(&mut snippet.chars().peekable(), &mut text, false);
    text
}

fn expand_snippet(chars: &mut Peekable<Chars<'_>>, text: &mut String, nested: bool) {
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next_if(|c| matches!(c, '$' | '}' | '\\')) {
                Some(escaped) => text.push(escaped),
                None => text.push('\\'),
            },
            '}' if nested => return,
            '$' if chars.peek().is_some_and(char::is_ascii_digit) => {
                while chars.next_if(char::is_ascii_digit).is_some() {}
            }
            '$' if chars.next_if_eq(&'{').is_some() => {
                while chars.next_if(char::is_ascii_digit).is_some() {}
                match chars.next() {
                    Some(':') => expand_snippet(chars, text, true),
                    Some('|') => {
                        let mut first = true;
                        while let Some(c) = chars.next() {
                            match c {
                                '\\' => {
                                    if let Some(escaped) = chars.next()
                                        && first
                                    {
                                        text.push(escaped);
                                    }
                                }
                                ',' => first = false,
                                '|' => {
                                    chars.next_if_eq(&'}');
                                    break;
                                }
                                _ if first => text.push(c),
                                _ => {}
                            }
                        }
                    }
                    _ => {}
                }
            }
            _ => text.push(c),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_snippets() {
        assert_eq!(snippet_text("foo($0)"), "foo()");
        assert_eq!(snippet_text("foo(${1:a}, ${2:b})$0"), "foo(a, b)");
        assert_eq!(snippet_text("if ${1:x == {y\\}} {$0}"), "if x == {y} {}");
        assert_eq!(snippet_text("${1|one,two|}"), "one");
        assert_eq!(snippet_text("\\$1 costs \\\\ ${}"), "$1 costs \\ ");
        assert_eq!(snippet_text("plain"), "plain");
    }
}
