//! Completion in the Rust code injected into doc comments by
//! `rover_core::injected::RsDoctestLanguageInjector`: the contributors run on the injected file
//! and the insertion of their items is translated back to the documentation comment.

use std::sync::Arc;

use rover_base::ids::TreeId;
use rover_base::text::{TextRange, TextSize};
use rover_core::injected::{
    InjectedLanguage, MultiHostInjector, MultiHostRegistrar, RsDoctestLanguageInjector,
};
use rover_core::psi::completion_utils::{OriginalFile, original_file, set_original_file};
use rover_core::psi::element::{PsiNode, RsNode};
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::parser::parse_file_with_origin;
use rover_syntax::red::TreeOrigin;
use rover_syntax::text_edit::TextEdit;

use crate::framework::action::find_element_at;
use crate::framework::completion::{
    CompletionContributor, CompletionParameters, CompletionResultSet, InsertHandler,
    InsertionContext, LookupElement, collect_completions, find_prefix,
};
use crate::framework::editor::{Editor, InjectionHost};

/// Runs `contributors` on the doctest the completion position is in.
pub struct RsDoctestInjectionCompletionContributor {
    contributors: Vec<Arc<dyn CompletionContributor>>,
}

impl RsDoctestInjectionCompletionContributor {
    pub fn new(
        contributors: Vec<Arc<dyn CompletionContributor>>,
    ) -> RsDoctestInjectionCompletionContributor {
        RsDoctestInjectionCompletionContributor { contributors }
    }
}

impl CompletionContributor for RsDoctestInjectionCompletionContributor {
    fn fill_completion_variants(
        &self,
        db: &RoverDb,
        parameters: &CompletionParameters,
        result: &mut CompletionResultSet,
    ) {
        let Some(injected) = InjectedCompletion::new(db, parameters) else {
            return;
        };
        let contributors: Vec<&dyn CompletionContributor> =
            self.contributors.iter().map(|it| &**it).collect();
        let prefix = find_prefix(&injected.parameters.position, injected.parameters.offset);
        let layout = Arc::new(injected.layout);
        for mut item in collect_completions(db, &contributors, &injected.parameters, &prefix) {
            let handler = InjectedInsertHandler {
                inner: item.element.insert_handler().cloned(),
                layout: layout.clone(),
                host: injected.host,
                caret: parameters.offset,
            };
            item.element = item.element.with_shared_insert_handler(Arc::new(handler));
            result.add_result(item);
        }
        result.stop_here();
    }
}

/// The completion in the injected file of the code fence at the position of a completion of the
/// host file.
struct InjectedCompletion {
    parameters: CompletionParameters,
    layout: Layout,
    host: InjectionHost,
}

impl InjectedCompletion {
    fn new(db: &RoverDb, parameters: &CompletionParameters) -> Option<InjectedCompletion> {
        let fence = parameters
            .position
            .parent_ancestors()
            .find(|node| node.kind() == SyntaxKind::DOC_CODE_FENCE.raw())?;
        let host_root = fence.ancestors().last()?;
        let host_original = original_file(&host_root)?;
        let host_file = host_original.root.file_id()?;
        let dummy_edit = host_original.edit.iter().next()?;
        let dummy = dummy_edit.insert.as_str();
        let dummy_len = TextSize::of(dummy);
        if !dummy_edit.delete.is_empty() {
            return None;
        }

        let mut registrar = MultiHostRegistrar::new();
        RsDoctestLanguageInjector.get_languages_to_inject(
            db,
            &mut registrar,
            &PsiNode::new(RsNode::from(fence.clone())),
        );
        let injection = registrar
            .into_injections()
            .into_iter()
            .find(|it| it.language == InjectedLanguage::Rust)?;
        let fence_start = fence.text_range().start();
        let layout = Layout {
            pieces: injection
                .places
                .into_iter()
                .map(|place| Piece {
                    prefix: place.prefix.unwrap_or_default(),
                    suffix: place.suffix.unwrap_or_default(),
                    range: place.range_in_host + fence_start,
                })
                .collect(),
        };
        let copy_text = host_root.text();
        let injected_copy_text = layout.injected_text(&copy_text);
        let offset = layout.injected_offset(parameters.offset)?;

        let original_text = {
            let start = usize::from(offset);
            let end = start + usize::from(dummy_len);
            format!("{}{}", &injected_copy_text[..start], &injected_copy_text[end..])
        };
        let fence_range = fence.text_range();
        let host_range = TextRange::new(fence_range.start(), fence_range.end() - dummy_len);
        let origin = || TreeOrigin::Doctest {
            tree_id: TreeId::next_ephemeral(),
            host_file,
            host_range,
        };
        let original_root = parse_file_with_origin(&original_text, origin()).syntax_node();
        let copy_root = parse_file_with_origin(&injected_copy_text, origin()).syntax_node();
        set_original_file(
            &copy_root,
            OriginalFile {
                root: PsiNode::new(RsNode::from(original_root.clone())),
                edit: TextEdit::insert(offset, dummy),
            },
        );
        let position = find_element_at(&copy_root, offset)?;
        Some(InjectedCompletion {
            parameters: CompletionParameters {
                position,
                original_file: original_root,
                offset,
                completion_type: parameters.completion_type,
                invocation_count: parameters.invocation_count,
                out_of_scope_items_limit: parameters.out_of_scope_items_limit,
            },
            host: InjectionHost {
                file_id: host_file,
                range: host_range,
            },
            layout: Layout {
                pieces: layout
                    .pieces
                    .into_iter()
                    .map(|piece| Piece {
                        range: unshift_dummy(piece.range, parameters.offset, dummy_len),
                        ..piece
                    })
                    .collect(),
            },
        })
    }
}

/// The range in the original text of a range in the text with a dummy identifier of length
/// `dummy_len` inserted at `offset`.
fn unshift_dummy(range: TextRange, offset: TextSize, dummy_len: TextSize) -> TextRange {
    let unshift = |position: TextSize| {
        if position > offset {
            position - dummy_len
        } else {
            position
        }
    };
    TextRange::new(unshift(range.start()), unshift(range.end()))
}

/// A part of the injected text: the text of a range of the host with the synthetic text around.
#[derive(Debug, Clone)]
struct Piece {
    prefix: String,
    suffix: String,
    range: TextRange,
}

/// How the text of the injected file is assembled from the host text.
#[derive(Debug, Clone)]
struct Layout {
    pieces: Vec<Piece>,
}

impl Layout {
    fn injected_text(&self, host_text: &str) -> String {
        let mut text = String::new();
        for piece in &self.pieces {
            text.push_str(&piece.prefix);
            text.push_str(&host_text[piece.range]);
            text.push_str(&piece.suffix);
        }
        text
    }

    /// The start of the content of every piece in the injected text.
    fn content_starts(&self) -> Vec<TextSize> {
        let mut start = TextSize::new(0);
        self.pieces
            .iter()
            .map(|piece| {
                let content_start = start + TextSize::of(&piece.prefix);
                start = content_start + piece.range.len() + TextSize::of(&piece.suffix);
                content_start
            })
            .collect()
    }

    /// The offset in the injected text of a host offset in the content of a piece.
    fn injected_offset(&self, host_offset: TextSize) -> Option<TextSize> {
        let starts = self.content_starts();
        let index = self
            .pieces
            .iter()
            .position(|piece| piece.range.start() <= host_offset && host_offset < piece.range.end())
            .or_else(|| {
                self.pieces
                    .iter()
                    .position(|piece| piece.range.end() == host_offset)
            })?;
        Some(starts[index] + (host_offset - self.pieces[index].range.start()))
    }

    /// The host offset of an offset in the injected text, `None` in the synthetic text. An
    /// offset between two pieces is the start of the content of the next one.
    fn host_offset(&self, injected_offset: TextSize) -> Option<TextSize> {
        let starts = self.content_starts();
        let in_content = self.pieces.iter().zip(&starts).find(|(piece, start)| {
            **start <= injected_offset && injected_offset < **start + piece.range.len()
        });
        if let Some((piece, start)) = in_content {
            return Some(piece.range.start() + (injected_offset - *start));
        }
        self.pieces
            .iter()
            .zip(&starts)
            .rev()
            .find(|(piece, start)| injected_offset == **start + piece.range.len())
            .map(|(piece, _)| piece.range.end())
    }

    /// The text of the host before the content of the piece with the injected offset in the
    /// line, to start the lines inserted into the host with.
    fn line_prefix(&self, host_text: &str, host_offset: TextSize) -> String {
        let piece = self
            .pieces
            .iter()
            .find(|piece| piece.range.start() <= host_offset && host_offset <= piece.range.end());
        let Some(piece) = piece else {
            return String::new();
        };
        let start = usize::from(piece.range.start());
        let line_start = host_text[..start].rfind('\n').map_or(0, |index| index + 1);
        host_text[line_start..start].to_owned()
    }

    /// The same layout after the text in `replaced` of the host was replaced with text of
    /// `new_len`.
    fn after_replacement(&self, replaced: TextRange, new_len: TextSize) -> Layout {
        let shift = |position: TextSize, is_end: bool| {
            let moves = if is_end {
                position >= replaced.end()
            } else {
                position > replaced.start()
            };
            if moves {
                position + new_len - replaced.len()
            } else {
                position
            }
        };
        Layout {
            pieces: self
                .pieces
                .iter()
                .map(|piece| Piece {
                    range: TextRange::new(
                        shift(piece.range.start(), false),
                        shift(piece.range.end(), true),
                    ),
                    ..piece.clone()
                })
                .collect(),
        }
    }
}

/// An indel of the injected text and the indel of the host it is translated to.
struct MappedIndel {
    injected_len: TextSize,
    injected_insert_len: TextSize,
    host_range: TextRange,
    host_insert: String,
    line_prefix_len: usize,
}

impl Layout {
    /// Translates `edit` of the injected text to the edit of the host text `host_text`: the lines
    /// inserted in the code of a doc comment start with the text before the code of its line.
    fn translate_edit(&self, host_text: &str, edit: &TextEdit) -> Option<Vec<MappedIndel>> {
        edit.iter()
            .map(|indel| {
                let start = self.host_offset(indel.delete.start())?;
                let end = self.host_offset(indel.delete.end())?;
                if start > end {
                    return None;
                }
                let line_prefix = self.line_prefix(host_text, start);
                Some(MappedIndel {
                    injected_len: indel.delete.len(),
                    injected_insert_len: TextSize::of(&indel.insert),
                    host_range: TextRange::new(start, end),
                    host_insert: indel
                        .insert
                        .replace('\n', &format!("\n{line_prefix}")),
                    line_prefix_len: line_prefix.len(),
                })
            })
            .collect()
    }

    /// The host offset of an offset of the injected text after the edit translated to
    /// `indels`, `injected_start` are the starts of the indels in the text before the edit.
    fn host_offset_after_edit(
        &self,
        indels: &[MappedIndel],
        injected_starts: &[TextSize],
        offset: TextSize,
    ) -> Option<TextSize> {
        let mut injected_delta = 0i64;
        let mut host_delta = 0i64;
        for (indel, &injected_start) in indels.iter().zip(injected_starts) {
            let new_start = i64::from(u32::from(injected_start)) + injected_delta;
            let new_end = new_start + i64::from(u32::from(indel.injected_insert_len));
            let offset_i64 = i64::from(u32::from(offset));
            let host_start = i64::from(u32::from(indel.host_range.start())) + host_delta;
            if offset_i64 < new_start {
                break;
            }
            if offset_i64 <= new_end {
                let inserted = &indel.host_insert;
                let mut host_offset = 0usize;
                let mut injected_offset = 0i64;
                for c in inserted.chars() {
                    if injected_offset == offset_i64 - new_start {
                        break;
                    }
                    host_offset += c.len_utf8();
                    injected_offset += 1;
                    if c == '\n' {
                        host_offset += indel.line_prefix_len;
                    }
                }
                return u32::try_from(host_start + host_offset as i64)
                    .ok()
                    .map(TextSize::new);
            }
            injected_delta +=
                i64::from(u32::from(indel.injected_insert_len)) - i64::from(u32::from(indel.injected_len));
            host_delta += i64::from(u32::try_from(indel.host_insert.len()).ok()?)
                - i64::from(u32::from(indel.host_range.len()));
        }
        let before_edit = u32::try_from(i64::from(u32::from(offset)) - injected_delta).ok()?;
        let host_offset = self.host_offset(TextSize::new(before_edit))?;
        u32::try_from(i64::from(u32::from(host_offset)) + host_delta)
            .ok()
            .map(TextSize::new)
    }
}

/// Runs the insert handler of an item of the injected file in an editor of the injected text and
/// applies the modifications to the host.
struct InjectedInsertHandler {
    inner: Option<Arc<dyn InsertHandler>>,
    layout: Arc<Layout>,
    host: InjectionHost,
    /// The caret of the completion in the host, before the item was inserted.
    caret: TextSize,
}

impl InsertHandler for InjectedInsertHandler {
    fn handle_insert(&self, context: &mut InsertionContext<'_>, item: &LookupElement) {
        let Some(inner) = &self.inner else {
            return;
        };
        let start = context.start_offset();
        let replaced = TextRange::new(start, self.caret.max(start));
        let new_len = context.selection_end_offset() - start;
        let layout = self.layout.after_replacement(replaced, new_len);
        let host_text = context.editor.text().to_owned();
        let (Some(start), Some(selection_end), Some(identifier_end), Some(caret)) = (
            layout.injected_offset(context.start_offset()),
            layout.injected_offset(context.selection_end_offset()),
            layout.injected_offset(context.identifier_end_offset()),
            layout.injected_offset(context.editor.caret_offset()),
        ) else {
            return;
        };

        let mut editor = Editor::new_injected(self.host, layout.injected_text(&host_text));
        editor.move_caret_to_offset(caret);
        let (tail, add_completion_char) = {
            let mut injected_context = InsertionContext::new(
                context.db,
                &mut editor,
                start,
                selection_end,
                identifier_end,
                context.completion_char(),
            );
            injected_context.set_add_completion_char(context.should_add_completion_char());
            inner.handle_insert(&mut injected_context, item);
            (
                injected_context.tail_offset(),
                injected_context.should_add_completion_char(),
            )
        };
        let edit = editor.document().pending_edit().clone();
        let Some(indels) = layout.translate_edit(&host_text, &edit) else {
            tracing::error!("cannot translate the insertion into a doctest to its host");
            return;
        };
        let injected_starts: Vec<TextSize> = edit.iter().map(|indel| indel.delete.start()).collect();
        let host_caret =
            layout.host_offset_after_edit(&indels, &injected_starts, editor.caret_offset());
        let host_tail = layout.host_offset_after_edit(&indels, &injected_starts, tail);

        let mut builder = TextEdit::builder();
        for indel in &indels {
            builder.replace(indel.host_range, indel.host_insert.as_str());
        }
        let applied = builder
            .finish()
            .and_then(|host_edit| context.editor.apply_edit(&host_edit));
        if let Err(error) = applied {
            tracing::error!("cannot apply the insertion into a doctest to its host: {error}");
            return;
        }
        if let Some(caret) = host_caret {
            context.editor.move_caret_to_offset(caret);
        }
        if let Some(tail) = host_tail {
            context.set_tail_offset(tail);
        }
        context.set_add_completion_char(add_completion_char);
    }
}
