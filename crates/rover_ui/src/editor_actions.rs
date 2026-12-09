//! Quick editor surfaces: surround with, expression type, join lines and friends.
//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/hints/type/RsExpressionTypeProvider.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/actions/ShareInPlaygroundAction.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/actions/RsCreateFileAction.kt

use std::{cell::RefCell, ops::Range, rc::Rc, sync::Arc};

use anyhow::Result;
use db::kvp::Dismissable;
use editor::{
    Editor, GotoDefinitionKind, HighlightKey, SelectionEffects, actions::Paste,
    hover_links::HoverLink,
};
use gpui::{
    App, ClipboardItem, DismissEvent, Entity, EntityId, EventEmitter, FocusHandle, Focusable, Task,
    WeakEntity, Window,
};
use language::{Buffer, point_from_lsp, point_to_lsp};
use lsp::{Position, TextDocumentIdentifier, TextDocumentPositionParams, Uri};
use picker::{Picker, PickerDelegate};
use text::{Bias, PointUtf16, ToPointUtf16 as _};
use ui::{
    Checkbox, HighlightedLabel, ListItem, ListItemSpacing, Modal, ModalFooter, ModalHeader,
    Section, ToggleState, prelude::*,
};
use util::ResultExt as _;
use workspace::{
    ModalView, OpenOptions, Toast, Workspace,
    notifications::{NotificationId, simple_message_notification::MessageNotification},
};

use crate::{
    RoverClient,
    actions::{
        ConfigureCargoFeatures, ExpandSelection, GoToSuper, JoinLines, MoveStatementDown,
        MoveStatementLeft, MoveStatementRight, MoveStatementUp, NewRustFile, PasteAsRustStruct,
        ShareInPlayground, ShowExpressionType, ShrinkSelection, SmartEnter, SurroundWith,
    },
    protocol::{
        self, CONFIGURE_CARGO_FEATURES_COMMAND, CargoModifyFeaturesParams,
        ConfigureCargoFeaturesArgs, CreateFileParams, EditResult, EmptyParams, ExpressionTypeInfo,
        ExpressionTypeParams, FeatureState, JoinLinesParams, MoveDirection, MoveStatementParams,
        PasteTransformMode, PasteTransformParams, RoverRequest, ShareInPlaygroundParams,
        ShareInPlaygroundResult, SurroundWithApplyParams, SurroundWithListParams,
    },
};

pub fn init(cx: &mut App) {
    cx.observe_new(|editor: &mut Editor, _, cx| {
        if editor.mode().is_full() {
            register_editor_actions(editor, cx);
        }
    })
    .detach();

    Editor::register_custom_client_command(
        CONFIGURE_CARGO_FEATURES_COMMAND,
        |_, arguments, editor, window, cx| {
            let Some(args) = arguments.first().and_then(|argument| {
                serde_json::from_value::<ConfigureCargoFeaturesArgs>(argument.clone()).log_err()
            }) else {
                return;
            };
            let (Some(workspace), Some(client)) =
                (editor.workspace(), RoverClient::for_editor(editor, cx))
            else {
                return;
            };
            configure_cargo_features(workspace.downgrade(), client, args, window, cx);
        },
        cx,
    );
}

fn register_editor_actions(editor: &mut Editor, cx: &mut Context<Editor>) {
    let handle = cx.entity().downgrade();
    let selection_history = Rc::new(RefCell::new(SelectionStack::default()));

    fn on<A: gpui::Action>(
        editor: &mut Editor,
        handle: &WeakEntity<Editor>,
        handler: impl Fn(Entity<Editor>, &mut Window, &mut App) + 'static,
    ) {
        let handle = handle.clone();
        editor
            .register_action(move |_: &A, window, cx| {
                if let Some(editor) = handle.upgrade() {
                    handler(editor, window, cx);
                }
            })
            .detach();
    }

    on::<SurroundWith>(editor, &handle, surround_with);
    on::<ShowExpressionType>(editor, &handle, show_expression_type);
    on::<ConfigureCargoFeatures>(editor, &handle, configure_features_for_manifest);
    on::<JoinLines>(editor, &handle, join_lines);
    on::<MoveStatementUp>(editor, &handle, |editor, window, cx| {
        move_statement(editor, MoveDirection::Up, window, cx)
    });
    on::<MoveStatementDown>(editor, &handle, |editor, window, cx| {
        move_statement(editor, MoveDirection::Down, window, cx)
    });
    on::<MoveStatementLeft>(editor, &handle, |editor, window, cx| {
        move_statement(editor, MoveDirection::Left, window, cx)
    });
    on::<MoveStatementRight>(editor, &handle, |editor, window, cx| {
        move_statement(editor, MoveDirection::Right, window, cx)
    });
    on::<SmartEnter>(editor, &handle, smart_enter);
    on::<GoToSuper>(editor, &handle, go_to_super);
    on::<ExpandSelection>(editor, &handle, {
        let history = selection_history.clone();
        move |editor, window, cx| expand_selection(editor, history.clone(), window, cx)
    });
    on::<ShrinkSelection>(editor, &handle, move |editor, window, cx| {
        shrink_selection(editor, &selection_history, window, cx)
    });
    on::<PasteAsRustStruct>(editor, &handle, paste_as_rust_struct);
    on::<NewRustFile>(editor, &handle, new_rust_file);
    on::<ShareInPlayground>(editor, &handle, share_in_playground);
}

/// The selections of an editor that fall into the buffer of its newest selection.
pub(crate) struct BufferSelection {
    pub buffer: Entity<Buffer>,
    pub client: RoverClient,
    pub uri: Uri,
    /// Selected ranges in the buffer, the newest selection last.
    pub ranges: Vec<Range<PointUtf16>>,
    /// The head of the newest selection.
    pub cursor: PointUtf16,
}

impl BufferSelection {
    pub fn of(editor: &Editor, cx: &App) -> Option<Self> {
        let multi_buffer = editor.buffer().read(cx);
        let newest = editor.selections.newest_anchor();
        let (buffer, head) = multi_buffer.text_anchor_for_position(newest.head(), cx)?;
        let snapshot = buffer.read(cx).snapshot();
        let to_buffer_range = |selection: &text::Selection<multi_buffer::Anchor>| {
            let (start_buffer, start) =
                multi_buffer.text_anchor_for_position(selection.start, cx)?;
            let (end_buffer, end) = multi_buffer.text_anchor_for_position(selection.end, cx)?;
            (start_buffer == buffer && end_buffer == buffer)
                .then(|| start.to_point_utf16(&snapshot)..end.to_point_utf16(&snapshot))
        };
        let mut ranges = editor
            .selections
            .disjoint_anchors()
            .iter()
            .filter(|selection| selection.id != newest.id)
            .filter_map(&to_buffer_range)
            .collect::<Vec<_>>();
        ranges.extend(to_buffer_range(newest));
        let client = RoverClient::for_buffer(editor.project()?, &buffer, cx)?;
        let uri = document_uri(buffer.read(cx), cx)?;
        Some(Self {
            cursor: head.to_point_utf16(&snapshot),
            buffer,
            client,
            uri,
            ranges,
        })
    }

    pub fn text_document(&self) -> TextDocumentIdentifier {
        TextDocumentIdentifier::new(self.uri.clone())
    }

    pub fn position(&self) -> Position {
        point_to_lsp(self.cursor)
    }

    pub fn position_params(&self) -> TextDocumentPositionParams {
        TextDocumentPositionParams::new(self.text_document(), self.position())
    }

    pub fn newest_range(&self) -> lsp::Range {
        let newest = self
            .ranges
            .last()
            .cloned()
            .unwrap_or(self.cursor..self.cursor);
        lsp_range(newest)
    }

    pub fn lsp_ranges(&self) -> Vec<lsp::Range> {
        self.ranges.iter().cloned().map(lsp_range).collect()
    }
}

fn lsp_range(range: Range<PointUtf16>) -> lsp::Range {
    lsp::Range::new(point_to_lsp(range.start), point_to_lsp(range.end))
}

pub(crate) fn document_uri(buffer: &Buffer, cx: &App) -> Option<Uri> {
    let file = project::File::from_dyn(buffer.file())?;
    let abs_path = file.worktree.read(cx).absolutize(&file.path);
    Uri::from_file_path(abs_path).ok()
}

/// Replaces the editor selections with the given ranges of `buffer`.
pub(crate) fn select_lsp_ranges(
    editor: &mut Editor,
    buffer: &Entity<Buffer>,
    ranges: &[lsp::Range],
    window: &mut Window,
    cx: &mut Context<Editor>,
) {
    let snapshot = buffer.read(cx).snapshot();
    let multi_buffer = editor.buffer().read(cx).snapshot(cx);
    let ranges = ranges
        .iter()
        .filter_map(|range| {
            let start = snapshot.clip_point_utf16(point_from_lsp(range.start), Bias::Left);
            let end = snapshot.clip_point_utf16(point_from_lsp(range.end), Bias::Left);
            multi_buffer
                .anchor_range_in_buffer(snapshot.anchor_before(start)..snapshot.anchor_after(end))
        })
        .collect::<Vec<_>>();
    if ranges.is_empty() {
        return;
    }
    editor.change_selections(SelectionEffects::default(), window, cx, |selections| {
        selections.select_anchor_ranges(ranges)
    });
}

pub(crate) fn show_error_toast<T: 'static>(
    workspace: &WeakEntity<Workspace>,
    message: impl Into<String>,
    cx: &mut App,
) {
    let message = message.into();
    workspace
        .update(cx, |workspace, cx| {
            workspace.show_toast(Toast::new(NotificationId::unique::<T>(), message), cx)
        })
        .ok();
}

/// Sends an editing request and moves the selection to the range the server reports.
fn apply_edit(
    editor: Entity<Editor>,
    buffer: Entity<Buffer>,
    request: Task<Result<EditResult>>,
    window: &mut Window,
    cx: &mut App,
) {
    window
        .spawn(cx, async move |cx| {
            let result = request.await?;
            if let Some(selection) = result.selection.filter(|_| result.applied) {
                editor.update_in(cx, |editor, window, cx| {
                    select_lsp_ranges(editor, &buffer, &[selection], window, cx)
                })?;
            }
            anyhow::Ok(())
        })
        .detach_and_log_err(cx);
}

fn join_lines(editor: Entity<Editor>, window: &mut Window, cx: &mut App) {
    let Some(target) = BufferSelection::of(editor.read(cx), cx) else {
        return;
    };
    let request = target.client.request::<protocol::JoinLines>(
        JoinLinesParams {
            text_document: target.text_document(),
            ranges: target.lsp_ranges(),
        },
        cx,
    );
    apply_edit(editor, target.buffer, request, window, cx);
}

fn move_statement(
    editor: Entity<Editor>,
    direction: MoveDirection,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(target) = BufferSelection::of(editor.read(cx), cx) else {
        return;
    };
    let request = target.client.request::<protocol::MoveStatement>(
        MoveStatementParams {
            text_document: target.text_document(),
            selection: target.newest_range(),
            direction,
        },
        cx,
    );
    apply_edit(editor, target.buffer, request, window, cx);
}

fn smart_enter(editor: Entity<Editor>, window: &mut Window, cx: &mut App) {
    let Some(target) = BufferSelection::of(editor.read(cx), cx) else {
        return;
    };
    let request = target
        .client
        .request::<protocol::SmartEnter>(target.position_params(), cx);
    let buffer = target.buffer;
    window
        .spawn(cx, async move |cx| {
            let result = request.await?;
            if let Some(position) = result.position.filter(|_| result.applied) {
                editor.update_in(cx, |editor, window, cx| {
                    let caret = lsp::Range::new(position, position);
                    select_lsp_ranges(editor, &buffer, &[caret], window, cx)
                })?;
            }
            anyhow::Ok(())
        })
        .detach_and_log_err(cx);
}

fn go_to_super(editor: Entity<Editor>, window: &mut Window, cx: &mut App) {
    let Some(target) = BufferSelection::of(editor.read(cx), cx) else {
        return;
    };
    let server_id = target.client.server_id();
    let request = target
        .client
        .request::<protocol::GotoSuper>(target.position_params(), cx);
    window
        .spawn(cx, async move |cx| {
            let result = request.await?;
            if result.locations.is_empty() {
                return Ok(());
            }
            let links = result
                .locations
                .into_iter()
                .map(|link| {
                    HoverLink::LspLocation(
                        lsp::Location::new(link.target_uri, link.target_selection_range),
                        server_id,
                    )
                })
                .collect();
            let navigate = editor.update_in(cx, |editor, window, cx| {
                editor.navigate_to_hover_links(
                    Some(GotoDefinitionKind::Declaration),
                    links,
                    None,
                    false,
                    window,
                    cx,
                )
            })?;
            navigate.await?;
            anyhow::Ok(())
        })
        .detach_and_log_err(cx);
}

fn paste_as_rust_struct(editor: Entity<Editor>, window: &mut Window, cx: &mut App) {
    let Some(target) = BufferSelection::of(editor.read(cx), cx) else {
        return;
    };
    let Some(pasted_text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
        return;
    };
    let request = target.client.request::<protocol::PasteTransform>(
        PasteTransformParams {
            text_document: target.text_document(),
            range: target.newest_range(),
            pasted_text,
            mode: PasteTransformMode::JsonToStruct,
        },
        cx,
    );
    window
        .spawn(cx, async move |cx| {
            let result = request.await;
            let applied = result.as_ref().is_ok_and(|result| result.applied);
            if !applied {
                editor.update_in(cx, |editor, window, cx| editor.paste(&Paste, window, cx))?;
            }
            result.map(drop)
        })
        .detach_and_log_err(cx);
}

/// Previous selections of an editor, restored by `ShrinkSelection` after `ExpandSelection`.
#[derive(Debug)]
pub struct SelectionStack<T> {
    previous: Vec<Vec<T>>,
    expanded: Option<Vec<T>>,
}

impl<T> Default for SelectionStack<T> {
    fn default() -> Self {
        Self {
            previous: Vec::new(),
            expanded: None,
        }
    }
}

impl<T: Clone + PartialEq> SelectionStack<T> {
    /// Records that `previous` was expanded to `expanded`. History recorded for a different
    /// selection than `previous` is dropped.
    pub fn push(&mut self, previous: Vec<T>, expanded: Vec<T>) {
        if self.expanded.as_ref() != Some(&previous) {
            self.previous.clear();
        }
        self.previous.push(previous);
        self.expanded = Some(expanded);
    }

    /// Returns the selection that `current` was expanded from, if `current` is the result of the
    /// last expansion.
    pub fn pop(&mut self, current: &[T]) -> Option<Vec<T>> {
        if self.expanded.as_deref() != Some(current) {
            self.clear();
            return None;
        }
        let previous = self.previous.pop()?;
        self.expanded = Some(previous.clone());
        Some(previous)
    }

    pub fn clear(&mut self) {
        self.previous.clear();
        self.expanded = None;
    }

    pub fn depth(&self) -> usize {
        self.previous.len()
    }
}

type SelectionHistory = Rc<RefCell<SelectionStack<(EntityId, lsp::Range)>>>;

enum SelectionRangeRequest {}

impl RoverRequest for SelectionRangeRequest {
    type Params = lsp::SelectionRangeParams;
    type Result = Option<Vec<lsp::SelectionRange>>;
    const METHOD: &'static str = "textDocument/selectionRange";
}

fn contains(outer: &lsp::Range, inner: &lsp::Range) -> bool {
    outer.start <= inner.start && inner.end <= outer.end
}

/// The innermost range of `chain` that strictly contains `current`.
pub fn enclosing_range(chain: &lsp::SelectionRange, current: &lsp::Range) -> Option<lsp::Range> {
    let mut node = Some(chain);
    while let Some(range) = node {
        if contains(&range.range, current) && range.range != *current {
            return Some(range.range);
        }
        node = range.parent.as_deref();
    }
    None
}

fn expand_selection(
    editor: Entity<Editor>,
    history: SelectionHistory,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(target) = BufferSelection::of(editor.read(cx), cx) else {
        return;
    };
    let current = target.lsp_ranges();
    let request = target.client.request::<SelectionRangeRequest>(
        lsp::SelectionRangeParams {
            text_document: target.text_document(),
            positions: current.iter().map(|range| range.start).collect(),
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
        },
        cx,
    );
    let buffer = target.buffer;
    window
        .spawn(cx, async move |cx| {
            let chains = request.await?.unwrap_or_default();
            let expanded = current
                .iter()
                .zip(chains.iter().map(Some).chain(std::iter::repeat(None)))
                .map(|(range, chain)| {
                    chain
                        .and_then(|chain| enclosing_range(chain, range))
                        .unwrap_or(*range)
                })
                .collect::<Vec<_>>();
            if expanded == current {
                return Ok(());
            }
            let buffer_id = buffer.entity_id();
            let tag = |ranges: &[lsp::Range]| {
                ranges
                    .iter()
                    .map(|range| (buffer_id, *range))
                    .collect::<Vec<_>>()
            };
            history.borrow_mut().push(tag(&current), tag(&expanded));
            editor.update_in(cx, |editor, window, cx| {
                select_lsp_ranges(editor, &buffer, &expanded, window, cx)
            })?;
            anyhow::Ok(())
        })
        .detach_and_log_err(cx);
}

fn shrink_selection(
    editor: Entity<Editor>,
    history: &SelectionHistory,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(target) = BufferSelection::of(editor.read(cx), cx) else {
        return;
    };
    let buffer_id = target.buffer.entity_id();
    let current = target
        .lsp_ranges()
        .into_iter()
        .map(|range| (buffer_id, range))
        .collect::<Vec<_>>();
    let Some(previous) = history.borrow_mut().pop(&current) else {
        return;
    };
    let ranges = previous
        .into_iter()
        .map(|(_, range)| range)
        .collect::<Vec<_>>();
    editor.update(cx, |editor, cx| {
        select_lsp_ranges(editor, &target.buffer, &ranges, window, cx)
    });
}

/// An entry of a [`ChoicePicker`].
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub label: SharedString,
    pub detail: Option<SharedString>,
}

impl Choice {
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            label: label.into(),
            detail: None,
        }
    }

    pub fn detail(mut self, detail: impl Into<SharedString>) -> Self {
        self.detail = Some(detail.into());
        self
    }
}

/// Indices of the choices whose label contains every whitespace-separated word of `query`,
/// ignoring case.
pub fn filter_choices(choices: &[Choice], query: &str) -> Vec<usize> {
    let words = query
        .split_whitespace()
        .map(str::to_lowercase)
        .collect::<Vec<_>>();
    choices
        .iter()
        .enumerate()
        .filter(|(_, choice)| {
            let label = choice.label.to_lowercase();
            words.iter().all(|word| label.contains(word.as_str()))
        })
        .map(|(ix, _)| ix)
        .collect()
}

type ChoiceCallback = Box<dyn FnOnce(usize, &mut Window, &mut App)>;

/// A quick-pick over a fixed list of choices.
pub struct ChoicePicker {
    placeholder: Arc<str>,
    choices: Vec<Choice>,
    matches: Vec<usize>,
    selected_index: usize,
    on_select: Option<Box<dyn Fn(usize, &mut Window, &mut App)>>,
    on_confirm: Option<ChoiceCallback>,
    on_close: Option<Box<dyn FnOnce(&mut Window, &mut App)>>,
}

impl ChoicePicker {
    pub fn new(
        placeholder: impl Into<Arc<str>>,
        choices: Vec<Choice>,
        on_confirm: impl FnOnce(usize, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            placeholder: placeholder.into(),
            matches: (0..choices.len()).collect(),
            choices,
            selected_index: 0,
            on_select: None,
            on_confirm: Some(Box::new(on_confirm)),
            on_close: None,
        }
    }

    /// Called with the choice index whenever the selected entry changes.
    pub fn on_select(mut self, on_select: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Box::new(on_select));
        self
    }

    /// Called once when the picker is confirmed or dismissed.
    pub fn on_close(mut self, on_close: impl FnOnce(&mut Window, &mut App) + 'static) -> Self {
        self.on_close = Some(Box::new(on_close));
        self
    }

    fn notify_selected(&self, window: &mut Window, cx: &mut App) {
        if let (Some(on_select), Some(&choice)) =
            (&self.on_select, self.matches.get(self.selected_index))
        {
            on_select(choice, window, cx);
        }
    }

    fn close(&mut self, window: &mut Window, cx: &mut App) {
        if let Some(on_close) = self.on_close.take() {
            on_close(window, cx);
        }
    }
}

impl PickerDelegate for ChoicePicker {
    type ListItem = ListItem;

    fn name() -> &'static str {
        "rover choice picker"
    }

    fn match_count(&self) -> usize {
        self.matches.len()
    }

    fn selected_index(&self) -> usize {
        self.selected_index
    }

    fn set_selected_index(
        &mut self,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Picker<Self>>,
    ) {
        self.selected_index = ix;
        self.notify_selected(window, cx);
    }

    fn placeholder_text(&self, _window: &mut Window, _cx: &mut App) -> Arc<str> {
        self.placeholder.clone()
    }

    fn update_matches(
        &mut self,
        query: String,
        window: &mut Window,
        cx: &mut Context<Picker<Self>>,
    ) -> Task<()> {
        self.matches = filter_choices(&self.choices, &query);
        self.selected_index = self
            .selected_index
            .min(self.matches.len().saturating_sub(1));
        self.notify_selected(window, cx);
        Task::ready(())
    }

    fn confirm(&mut self, _secondary: bool, window: &mut Window, cx: &mut Context<Picker<Self>>) {
        let Some(&choice) = self.matches.get(self.selected_index) else {
            return;
        };
        self.close(window, cx);
        cx.emit(DismissEvent);
        if let Some(on_confirm) = self.on_confirm.take() {
            window.defer(cx, move |window, cx| on_confirm(choice, window, cx));
        }
    }

    fn dismissed(&mut self, window: &mut Window, cx: &mut Context<Picker<Self>>) {
        self.close(window, cx);
        cx.emit(DismissEvent);
    }

    fn render_match(
        &self,
        ix: usize,
        selected: bool,
        _window: &mut Window,
        _cx: &mut Context<Picker<Self>>,
    ) -> Option<Self::ListItem> {
        let choice = self.choices.get(*self.matches.get(ix)?)?;
        Some(
            ListItem::new(ix)
                .inset(true)
                .spacing(ListItemSpacing::Sparse)
                .toggle_state(selected)
                .child(HighlightedLabel::new(choice.label.clone(), Vec::new()))
                .end_slot::<Label>(choice.detail.clone().map(|detail| {
                    Label::new(detail)
                        .size(LabelSize::Small)
                        .color(Color::Muted)
                })),
        )
    }
}

fn open_choice_picker(
    workspace: &WeakEntity<Workspace>,
    picker: ChoicePicker,
    searchable: bool,
    window: &mut Window,
    cx: &mut App,
) {
    workspace
        .update(cx, |workspace, cx| {
            workspace.toggle_modal(window, cx, move |window, cx| {
                let picker = if searchable {
                    Picker::uniform_list(picker, window, cx)
                } else {
                    Picker::nonsearchable_uniform_list(picker, window, cx)
                };
                picker.initial_width(rems(28.))
            })
        })
        .ok();
}

fn surround_with(editor: Entity<Editor>, window: &mut Window, cx: &mut App) {
    let Some(workspace) = editor.read(cx).workspace() else {
        return;
    };
    let Some(target) = BufferSelection::of(editor.read(cx), cx) else {
        return;
    };
    let text_document = target.text_document();
    let selection = target.newest_range();
    let list = target.client.request::<protocol::SurroundWithList>(
        SurroundWithListParams {
            text_document: text_document.clone(),
            selection,
        },
        cx,
    );
    let workspace = workspace.downgrade();
    window
        .spawn(cx, async move |cx| {
            let items = list.await?.items;
            cx.update(|window, cx| {
                if items.is_empty() {
                    show_error_toast::<ChoicePicker>(
                        &workspace,
                        "Nothing to surround the selection with",
                        cx,
                    );
                    return;
                }
                let choices = items
                    .iter()
                    .map(|item| {
                        Choice::new(item.label.clone()).detail(match item.category {
                            protocol::SurrounderCategory::Expression => "expression",
                            protocol::SurrounderCategory::Statement => "statement",
                        })
                    })
                    .collect();
                let client = target.client.clone();
                let buffer = target.buffer.clone();
                let picker =
                    ChoicePicker::new("Surround with…", choices, move |ix, window, cx| {
                        let request = client.request::<protocol::SurroundWithApply>(
                            SurroundWithApplyParams {
                                text_document,
                                selection,
                                surrounder_id: items[ix].id.clone(),
                            },
                            cx,
                        );
                        apply_edit(editor, buffer, request, window, cx);
                    });
                open_choice_picker(&workspace, picker, true, window, cx);
            })?;
            anyhow::Ok(())
        })
        .detach_and_log_err(cx);
}

/// A rendered type, preceded by `alignment` columns of padding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlignedType {
    pub text: String,
    pub alignment: usize,
}

impl AlignedType {
    fn new(text: &str, alignment: usize) -> Self {
        Self {
            text: text.to_string(),
            alignment,
        }
    }

    fn adjust(self, offset: usize) -> Self {
        Self {
            alignment: self.alignment + offset,
            ..self
        }
    }

    /// The text padded with non-breaking spaces, so that the padding survives rendering.
    pub fn padded(&self) -> String {
        let mut padded = "\u{a0}".repeat(self.alignment);
        padded.push_str(&self.text);
        padded
    }
}

fn char_index_of(haystack: &str, needle: &str) -> usize {
    haystack
        .find(needle)
        .map_or(0, |byte_ix| haystack[..byte_ix].chars().count())
}

fn align_pair(ty1: &str, ty2: &str) -> (AlignedType, AlignedType) {
    (
        AlignedType::new(ty1, char_index_of(ty2, ty1)),
        AlignedType::new(ty2, char_index_of(ty1, ty2)),
    )
}

/// Aligns the type of an expression and its coerced type on the dereferenced type they share.
pub fn align_types(ty: &str, deref_ty: &str, coerced_ty: &str) -> (AlignedType, AlignedType) {
    let (t1, t2) = align_pair(ty, deref_ty);
    let (t2a, t3) = align_pair(deref_ty, coerced_ty);
    if t2a.alignment > t2.alignment {
        (t1.adjust(t2a.alignment - t2.alignment), t3)
    } else {
        (t1, t3.adjust(t2.alignment - t2a.alignment))
    }
}

/// What the expression type popover shows for an expression.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TypeHint {
    Plain(String),
    Coerced { ty: String, coerced_ty: String },
}

impl TypeHint {
    pub fn new(info: &ExpressionTypeInfo) -> Self {
        match &info.coerced_ty {
            Some(coerced_ty) => {
                let deref_ty = info.deref_ty.as_deref().unwrap_or(&info.ty);
                let (ty, coerced_ty) = align_types(&info.ty, deref_ty, coerced_ty);
                Self::Coerced {
                    ty: ty.padded(),
                    coerced_ty: coerced_ty.padded(),
                }
            }
            None => Self::Plain(info.ty.clone()),
        }
    }
}

fn expression_label(text: &str) -> String {
    const MAX_CHARS: usize = 80;
    let text = text.trim();
    let first_line = text.lines().next().unwrap_or_default();
    let mut label = first_line.chars().take(MAX_CHARS).collect::<String>();
    if label.len() < text.len() {
        label.push('…');
    }
    label
}

fn show_expression_type(editor: Entity<Editor>, window: &mut Window, cx: &mut App) {
    let Some(workspace) = editor.read(cx).workspace() else {
        return;
    };
    let Some(target) = BufferSelection::of(editor.read(cx), cx) else {
        return;
    };
    let selection = target.newest_range();
    let request = target.client.request::<protocol::ExpressionType>(
        ExpressionTypeParams {
            text_document: target.text_document(),
            position: target.position(),
            selection: (selection.start != selection.end).then_some(selection),
        },
        cx,
    );
    let workspace = workspace.downgrade();
    let buffer = target.buffer;
    window
        .spawn(cx, async move |cx| {
            let expressions = request.await?.expressions;
            cx.update(|window, cx| match expressions.as_slice() {
                [] => show_error_toast::<ExpressionTypePopover>(
                    &workspace,
                    "Select an expression",
                    cx,
                ),
                [info] => ExpressionTypePopover::show(&workspace, info, window, cx),
                _ => choose_expression(workspace, editor, buffer, expressions, window, cx),
            })?;
            anyhow::Ok(())
        })
        .detach_and_log_err(cx);
}

fn choose_expression(
    workspace: WeakEntity<Workspace>,
    editor: Entity<Editor>,
    buffer: Entity<Buffer>,
    expressions: Vec<ExpressionTypeInfo>,
    window: &mut Window,
    cx: &mut App,
) {
    let expressions = Rc::new(expressions);
    let choices = expressions
        .iter()
        .map(|info| Choice::new(expression_label(&info.text)))
        .collect();
    let highlight = {
        let editor = editor.downgrade();
        let expressions = expressions.clone();
        move |ix: usize, _: &mut Window, cx: &mut App| {
            let Some(info) = expressions.get(ix) else {
                return;
            };
            editor
                .update(cx, |editor, cx| {
                    let snapshot = buffer.read(cx).snapshot();
                    let start =
                        snapshot.clip_point_utf16(point_from_lsp(info.range.start), Bias::Left);
                    let end = snapshot.clip_point_utf16(point_from_lsp(info.range.end), Bias::Left);
                    let Some(range) = editor
                        .buffer()
                        .read(cx)
                        .snapshot(cx)
                        .anchor_range_in_buffer(
                            snapshot.anchor_before(start)..snapshot.anchor_after(end),
                        )
                    else {
                        return;
                    };
                    editor.highlight_background(
                        HighlightKey::PickerPreview,
                        &[range],
                        |_, theme| theme.colors().editor_document_highlight_read_background,
                        cx,
                    );
                })
                .ok();
        }
    };
    let clear_highlight = {
        let editor = editor.downgrade();
        move |_: &mut Window, cx: &mut App| {
            editor
                .update(cx, |editor, cx| {
                    editor.clear_background_highlights(HighlightKey::PickerPreview, cx);
                })
                .ok();
        }
    };
    let picker = ChoicePicker::new("Expressions", choices, {
        let workspace = workspace.clone();
        move |ix, window, cx| {
            if let Some(info) = expressions.get(ix) {
                ExpressionTypePopover::show(&workspace, info, window, cx);
            }
        }
    })
    .on_select(highlight)
    .on_close(clear_highlight);
    open_choice_picker(&workspace, picker, false, window, cx);
}

/// A compact view of the type of an expression.
pub struct ExpressionTypePopover {
    hint: TypeHint,
    focus_handle: FocusHandle,
}

impl ExpressionTypePopover {
    fn show(
        workspace: &WeakEntity<Workspace>,
        info: &ExpressionTypeInfo,
        window: &mut Window,
        cx: &mut App,
    ) {
        let hint = TypeHint::new(info);
        workspace
            .update(cx, |workspace, cx| {
                workspace.toggle_modal(window, cx, |_, cx| Self {
                    hint,
                    focus_handle: cx.focus_handle(),
                })
            })
            .ok();
    }

    fn dismiss(&mut self, _: &menu::Cancel, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(DismissEvent);
    }
}

impl EventEmitter<DismissEvent> for ExpressionTypePopover {}
impl ModalView for ExpressionTypePopover {}

impl Focusable for ExpressionTypePopover {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for ExpressionTypePopover {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let row = |label: &'static str, ty: &str| {
            h_flex()
                .gap_2()
                .child(
                    div()
                        .w(rems(7.))
                        .child(Label::new(label).color(Color::Muted)),
                )
                .child(div().font_buffer(cx).child(ty.to_string()))
        };
        let content = match &self.hint {
            TypeHint::Plain(ty) => v_flex().child(div().font_buffer(cx).child(ty.clone())),
            TypeHint::Coerced { ty, coerced_ty } => v_flex()
                .gap_1()
                .child(row("Type:", ty))
                .child(row("Coerced type:", coerced_ty)),
        };
        v_flex()
            .key_context("ExpressionTypePopover")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::dismiss))
            .on_mouse_down_out(cx.listener(|_, _, _, cx| cx.emit(DismissEvent)))
            .elevation_2(cx)
            .px_3()
            .py_2()
            .child(content)
    }
}

/// The two quick-pick entries of `Configure features`.
pub const CONFIGURE_FEATURES_CHOICES: [(&str, FeatureState); 2] = [
    ("Enable all features", FeatureState::Enabled),
    ("Disable all features", FeatureState::Disabled),
];

fn configure_cargo_features(
    workspace: WeakEntity<Workspace>,
    client: RoverClient,
    args: ConfigureCargoFeaturesArgs,
    window: &mut Window,
    cx: &mut App,
) {
    let choices = CONFIGURE_FEATURES_CHOICES
        .iter()
        .map(|(label, _)| Choice::new(*label))
        .collect();
    let picker = ChoicePicker::new("Configure features", choices, move |ix, _, cx| {
        let request = client.request::<protocol::CargoModifyFeatures>(
            CargoModifyFeaturesParams {
                manifest_path: args.manifest_path,
                package_id: args.package_id,
                features: Vec::new(),
                state: CONFIGURE_FEATURES_CHOICES[ix].1,
            },
            cx,
        );
        cx.background_spawn(async move { request.await.map(drop) })
            .detach_and_log_err(cx);
    });
    open_choice_picker(&workspace, picker, false, window, cx);
}

/// Offers to enable or disable all features of the workspace package of the `Cargo.toml` that
/// is open in `editor`.
fn configure_features_for_manifest(editor: Entity<Editor>, window: &mut Window, cx: &mut App) {
    let Some(workspace) = editor.read(cx).workspace() else {
        return;
    };
    let Some(buffer) = editor.read(cx).active_buffer(cx) else {
        return;
    };
    let Some(path) = document_uri(buffer.read(cx), cx).and_then(|uri| uri.to_file_path().ok())
    else {
        return;
    };
    let Some(client) = RoverClient::for_buffer(workspace.read(cx).project(), &buffer, cx) else {
        return;
    };
    let request = client.request::<protocol::CargoWorkspace>(EmptyParams {}, cx);
    let workspace = workspace.downgrade();
    window
        .spawn(cx, async move |cx| {
            let projects = request.await?.projects;
            let package = projects
                .iter()
                .flat_map(|project| {
                    project
                        .root_package
                        .iter()
                        .chain(&project.workspace_members)
                })
                .find(|package| std::path::Path::new(&package.manifest_path) == path);
            let Some(package) = package else {
                return Ok(());
            };
            let args = ConfigureCargoFeaturesArgs {
                manifest_path: package.manifest_path.clone(),
                package_id: package.id.clone(),
            };
            cx.update(|window, cx| configure_cargo_features(workspace, client, args, window, cx))?;
            anyhow::Ok(())
        })
        .detach_and_log_err(cx);
}

struct ShareInPlaygroundConfirmation;

impl Dismissable for ShareInPlaygroundConfirmation {
    const KEY: &'static str = "rover-share-in-playground-confirmation-dismissed";
}

/// The question asked before uploading code to the Rust Playground.
pub fn share_confirmation_message(has_selection: bool, file_name: &str) -> String {
    if has_selection {
        "Do you want to upload selected text to the Rust Playground and make it public?".into()
    } else {
        format!("Do you want to upload {file_name} to the Rust Playground and make it public?")
    }
}

fn share_in_playground(editor: Entity<Editor>, window: &mut Window, cx: &mut App) {
    let Some(workspace) = editor.read(cx).workspace() else {
        return;
    };
    let Some(target) = BufferSelection::of(editor.read(cx), cx) else {
        return;
    };
    let selection = target.newest_range();
    let params = ShareInPlaygroundParams {
        text_document: target.text_document(),
        selection: (selection.start != selection.end).then_some(selection),
        execute: false,
    };
    let workspace = workspace.downgrade();
    if ShareInPlaygroundConfirmation::dismissed(cx) {
        upload_to_playground(workspace, target.client, params, cx);
        return;
    }
    let file_name = target
        .buffer
        .read(cx)
        .file()
        .map(|file| file.file_name(cx).to_string())
        .unwrap_or_default();
    let preview = target
        .client
        .request::<protocol::ShareInPlayground>(params.clone(), cx);
    let client = target.client;
    window
        .spawn(cx, async move |cx| {
            let ShareInPlaygroundResult::Preview(preview) = preview.await? else {
                anyhow::bail!("expected a playground preview");
            };
            let message = share_confirmation_message(preview.has_selection, &file_name);
            workspace.update_in(cx, |workspace, window, cx| {
                let upload_workspace = cx.entity().downgrade();
                workspace.toggle_modal(window, cx, |_, cx| {
                    ShareInPlaygroundModal::new(
                        message,
                        move |cx| upload_to_playground(upload_workspace, client, params, cx),
                        cx,
                    )
                })
            })?;
            anyhow::Ok(())
        })
        .detach_and_log_err(cx);
}

fn upload_to_playground(
    workspace: WeakEntity<Workspace>,
    client: RoverClient,
    params: ShareInPlaygroundParams,
    cx: &mut App,
) {
    let request = client.request::<protocol::ShareInPlayground>(
        ShareInPlaygroundParams {
            execute: true,
            ..params
        },
        cx,
    );
    cx.spawn(async move |cx| {
        let result = request.await;
        cx.update(|cx| {
            let url = match result {
                Ok(ShareInPlaygroundResult::Shared(shared)) => shared.url,
                Ok(ShareInPlaygroundResult::Preview(_)) => {
                    return show_error_toast::<ShareInPlaygroundModal>(
                        &workspace,
                        "Failed to share the code in the Rust Playground",
                        cx,
                    );
                }
                Err(error) => {
                    return show_error_toast::<ShareInPlaygroundModal>(
                        &workspace,
                        format!("Failed to share the code in the Rust Playground: {error:#}"),
                        cx,
                    );
                }
            };
            workspace
                .update(cx, |workspace, cx| {
                    workspace.show_notification(
                        NotificationId::unique::<ShareInPlaygroundModal>(),
                        cx,
                        |cx| {
                            cx.new(|cx| {
                                let copy_url = url.clone();
                                let open_url = url.clone();
                                MessageNotification::new(
                                    format!("Code shared in the Rust Playground: {url}"),
                                    cx,
                                )
                                .with_title("Share in Playground")
                                .primary_message("Copy URL")
                                .primary_on_click(move |_, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        copy_url.clone(),
                                    ));
                                    cx.emit(DismissEvent);
                                })
                                .secondary_message("Open in Browser")
                                .secondary_on_click(
                                    move |_, cx| {
                                        cx.open_url(&open_url);
                                        cx.emit(DismissEvent);
                                    },
                                )
                            })
                        },
                    )
                })
                .ok();
        })
    })
    .detach();
}

/// Asks for a confirmation before uploading code to the Rust Playground.
pub struct ShareInPlaygroundModal {
    message: SharedString,
    dont_ask_again: bool,
    on_confirm: Option<Box<dyn FnOnce(&mut App)>>,
    focus_handle: FocusHandle,
}

impl ShareInPlaygroundModal {
    fn new(
        message: String,
        on_confirm: impl FnOnce(&mut App) + 'static,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            message: message.into(),
            dont_ask_again: false,
            on_confirm: Some(Box::new(on_confirm)),
            focus_handle: cx.focus_handle(),
        }
    }

    fn confirm(&mut self, _: &menu::Confirm, _: &mut Window, cx: &mut Context<Self>) {
        if self.dont_ask_again {
            ShareInPlaygroundConfirmation::set_dismissed(true, cx);
        }
        let on_confirm = self.on_confirm.take();
        cx.emit(DismissEvent);
        if let Some(on_confirm) = on_confirm {
            on_confirm(cx);
        }
    }

    fn cancel(&mut self, _: &menu::Cancel, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(DismissEvent);
    }
}

impl EventEmitter<DismissEvent> for ShareInPlaygroundModal {}
impl ModalView for ShareInPlaygroundModal {}

impl Focusable for ShareInPlaygroundModal {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for ShareInPlaygroundModal {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .key_context("ShareInPlaygroundModal")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::confirm))
            .on_action(cx.listener(Self::cancel))
            .elevation_3(cx)
            .w(rems(30.))
            .child(
                Modal::new("share-in-playground", None)
                    .header(ModalHeader::new().headline("Share in Playground"))
                    .section(
                        Section::new()
                            .child(Label::new(self.message.clone()))
                            .child(
                                Checkbox::new(
                                    "share-in-playground-dont-ask",
                                    ToggleState::from(self.dont_ask_again),
                                )
                                .label("Don't ask again")
                                .on_click(cx.listener(
                                    |this, state: &ToggleState, _, cx| {
                                        this.dont_ask_again = state.selected();
                                        cx.notify();
                                    },
                                )),
                            ),
                    )
                    .footer(
                        ModalFooter::new().end_slot(
                            h_flex()
                                .gap_1()
                                .child(Button::new("cancel", "Cancel").on_click(cx.listener(
                                    |this, _, window, cx| this.cancel(&menu::Cancel, window, cx),
                                )))
                                .child(
                                    Button::new("share", "Share")
                                        .style(ButtonStyle::Filled)
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.confirm(&menu::Confirm, window, cx)
                                        })),
                                ),
                        ),
                    ),
            )
    }
}

/// The file name typed into the New Rust File modal, or `None` if there is nothing to create.
pub fn new_file_name(input: &str) -> Option<String> {
    let name = input.trim();
    (!name.is_empty()).then(|| name.to_string())
}

fn new_rust_file(editor: Entity<Editor>, window: &mut Window, cx: &mut App) {
    let Some(workspace) = editor.read(cx).workspace() else {
        return;
    };
    let Some(buffer) = editor.read(cx).active_buffer(cx) else {
        return;
    };
    let Some(client) = RoverClient::for_buffer(workspace.read(cx).project(), &buffer, cx) else {
        return;
    };
    let Some(directory) = document_uri(buffer.read(cx), cx)
        .and_then(|uri| uri.to_file_path().ok())
        .and_then(|path| Uri::from_file_path(path.parent()?).ok())
    else {
        return;
    };
    workspace.update(cx, |workspace, cx| {
        let handle = cx.entity().downgrade();
        workspace.toggle_modal(window, cx, |window, cx| {
            NewRustFileModal::new(handle, client, directory, window, cx)
        })
    });
}

/// Asks for the name of a new Rust file and whether to declare it as a module of its parent.
pub struct NewRustFileModal {
    workspace: WeakEntity<Workspace>,
    client: RoverClient,
    directory: Uri,
    name_editor: Entity<Editor>,
    attach_to_module: bool,
    error: Option<SharedString>,
    pending: Option<Task<()>>,
}

impl NewRustFileModal {
    fn new(
        workspace: WeakEntity<Workspace>,
        client: RoverClient,
        directory: Uri,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name_editor = cx.new(|cx| {
            let mut editor = Editor::single_line(window, cx);
            editor.set_placeholder_text("File name", window, cx);
            editor
        });
        cx.subscribe(&name_editor, |this: &mut Self, _, event, cx| {
            if let editor::EditorEvent::BufferEdited = event {
                if this.error.take().is_some() {
                    cx.notify();
                }
            }
        })
        .detach();
        Self {
            workspace,
            client,
            directory,
            name_editor,
            attach_to_module: true,
            error: None,
            pending: None,
        }
    }

    fn confirm(&mut self, _: &menu::Confirm, window: &mut Window, cx: &mut Context<Self>) {
        if self.pending.is_some() {
            return;
        }
        let Some(name) = new_file_name(&self.name_editor.read(cx).text(cx)) else {
            return;
        };
        let request = self.client.request::<protocol::CreateFile>(
            CreateFileParams {
                directory_uri: self.directory.clone(),
                name,
                attach_to_module: self.attach_to_module,
            },
            cx,
        );
        let workspace = self.workspace.clone();
        self.pending = Some(cx.spawn_in(window, async move |this, cx| {
            let result = request.await;
            this.update_in(cx, |this, window, cx| {
                this.pending = None;
                let created = match result {
                    Ok(result) => match (result.created_uri, result.validation_error) {
                        (_, Some(error)) => Err(error),
                        (Some(uri), None) => uri
                            .to_file_path()
                            .map_err(|()| format!("Cannot open {}", uri.as_str())),
                        (None, None) => Err("The file was not created".to_string()),
                    },
                    Err(error) => Err(format!("{error:#}")),
                };
                match created {
                    Ok(path) => {
                        cx.emit(DismissEvent);
                        workspace
                            .update(cx, |workspace, cx| {
                                workspace
                                    .open_abs_path(path, OpenOptions::default(), window, cx)
                                    .detach_and_log_err(cx);
                            })
                            .ok();
                    }
                    Err(error) => {
                        this.error = Some(error.into());
                        cx.notify();
                    }
                }
            })
            .ok();
        }));
    }

    fn cancel(&mut self, _: &menu::Cancel, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(DismissEvent);
    }
}

impl EventEmitter<DismissEvent> for NewRustFileModal {}
impl ModalView for NewRustFileModal {}

impl Focusable for NewRustFileModal {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.name_editor.focus_handle(cx)
    }
}

impl Render for NewRustFileModal {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .key_context("NewRustFileModal")
            .on_action(cx.listener(Self::confirm))
            .on_action(cx.listener(Self::cancel))
            .elevation_3(cx)
            .w(rems(28.))
            .child(
                Modal::new("new-rust-file", None)
                    .header(ModalHeader::new().headline("New Rust File"))
                    .section(
                        Section::new()
                            .child(
                                div()
                                    .px_2()
                                    .py_1()
                                    .border_1()
                                    .rounded_sm()
                                    .border_color(cx.theme().colors().border_variant)
                                    .child(self.name_editor.clone()),
                            )
                            .children(self.error.clone().map(|error| {
                                Label::new(error).size(LabelSize::Small).color(Color::Error)
                            }))
                            .child(
                                Checkbox::new(
                                    "attach-to-module",
                                    ToggleState::from(self.attach_to_module),
                                )
                                .label("Attach to parent module")
                                .on_click(cx.listener(
                                    |this, state: &ToggleState, _, cx| {
                                        this.attach_to_module = state.selected();
                                        cx.notify();
                                    },
                                )),
                            ),
                    )
                    .footer(
                        ModalFooter::new().end_slot(
                            h_flex()
                                .gap_1()
                                .child(Button::new("cancel", "Cancel").on_click(cx.listener(
                                    |this, _, window, cx| this.cancel(&menu::Cancel, window, cx),
                                )))
                                .child(
                                    Button::new("create", "Create")
                                        .style(ButtonStyle::Filled)
                                        .disabled(self.pending.is_some())
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.confirm(&menu::Confirm, window, cx)
                                        })),
                                ),
                        ),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(ty: &str, deref_ty: Option<&str>, coerced_ty: Option<&str>) -> ExpressionTypeInfo {
        ExpressionTypeInfo {
            range: lsp::Range::default(),
            text: "x".into(),
            ty: ty.into(),
            coerced_ty: coerced_ty.map(Into::into),
            deref_ty: deref_ty.map(Into::into),
        }
    }

    fn range(start: (u32, u32), end: (u32, u32)) -> lsp::Range {
        lsp::Range::new(Position::new(start.0, start.1), Position::new(end.0, end.1))
    }

    #[test]
    fn aligns_types_on_the_dereferenced_type() {
        let (ty, coerced) = align_types("Box<Vec<i32>>", "Vec<i32>", "&Vec<i32>");
        assert_eq!(ty, AlignedType::new("Box<Vec<i32>>", 0));
        assert_eq!(coerced, AlignedType::new("&Vec<i32>", 3));
        assert_eq!(coerced.padded(), "\u{a0}\u{a0}\u{a0}&Vec<i32>");

        let (ty, coerced) = align_types("&String", "str", "&str");
        assert_eq!(ty.alignment, 1);
        assert_eq!(coerced.alignment, 0);

        let (ty, coerced) = align_types("&mut [u8; 4]", "[u8; 4]", "&[u8]");
        assert_eq!((ty.alignment, coerced.alignment), (0, 5));
    }

    #[test]
    fn type_hint_shows_coerced_type_only_when_adjusted() {
        assert_eq!(
            TypeHint::new(&info("i32", None, None)),
            TypeHint::Plain("i32".into())
        );
        assert_eq!(
            TypeHint::new(&info("&&str", Some("&str"), Some("&str"))),
            TypeHint::Coerced {
                ty: "&&str".into(),
                coerced_ty: "\u{a0}&str".into(),
            }
        );
        assert_eq!(
            TypeHint::new(&info("[i32; 3]", None, Some("&[i32]"))),
            TypeHint::Coerced {
                ty: "[i32; 3]".into(),
                coerced_ty: "&[i32]".into(),
            }
        );
    }

    #[test]
    fn selection_stack_pushes_and_pops() {
        let mut stack = SelectionStack::default();
        let word = vec![range((0, 4), (0, 7))];
        let expr = vec![range((0, 0), (0, 12))];
        let stmt = vec![range((0, 0), (0, 13))];

        stack.push(word.clone(), expr.clone());
        stack.push(expr.clone(), stmt.clone());
        assert_eq!(stack.depth(), 2);

        assert_eq!(stack.pop(&stmt), Some(expr.clone()));
        assert_eq!(stack.pop(&expr), Some(word.clone()));
        assert_eq!(stack.pop(&word), None);

        stack.push(word.clone(), expr.clone());
        assert_eq!(stack.pop(&expr), Some(word.clone()));
        stack.push(word.clone(), stmt.clone());
        assert_eq!(stack.depth(), 1);
    }

    #[test]
    fn selection_stack_forgets_history_when_selection_moves() {
        let mut stack = SelectionStack::default();
        let word = vec![range((0, 4), (0, 7))];
        let expr = vec![range((0, 0), (0, 12))];
        let elsewhere = vec![range((5, 0), (5, 3))];

        stack.push(word, expr.clone());
        stack.push(elsewhere, vec![range((5, 0), (5, 9))]);
        assert_eq!(stack.depth(), 1);

        assert_eq!(stack.pop(&expr), None);
        assert_eq!(stack.depth(), 0);
    }

    #[test]
    fn finds_enclosing_selection_range() {
        let chain = lsp::SelectionRange {
            range: range((0, 4), (0, 7)),
            parent: Some(Box::new(lsp::SelectionRange {
                range: range((0, 0), (0, 12)),
                parent: Some(Box::new(lsp::SelectionRange {
                    range: range((0, 0), (1, 0)),
                    parent: None,
                })),
            })),
        };
        let caret = range((0, 5), (0, 5));
        assert_eq!(enclosing_range(&chain, &caret), Some(range((0, 4), (0, 7))));
        assert_eq!(
            enclosing_range(&chain, &range((0, 4), (0, 7))),
            Some(range((0, 0), (0, 12)))
        );
        assert_eq!(
            enclosing_range(&chain, &range((0, 2), (0, 9))),
            Some(range((0, 0), (0, 12)))
        );
        assert_eq!(enclosing_range(&chain, &range((0, 0), (1, 0))), None);
    }

    #[test]
    fn filters_choices_by_words() {
        let choices = vec![
            Choice::new("if expr"),
            Choice::new("if / else expr"),
            Choice::new("while expr"),
        ];
        assert_eq!(filter_choices(&choices, ""), vec![0, 1, 2]);
        assert_eq!(filter_choices(&choices, "IF"), vec![0, 1]);
        assert_eq!(filter_choices(&choices, "else if"), vec![1]);
        assert!(filter_choices(&choices, "loop").is_empty());
    }

    #[test]
    fn configure_features_offers_enable_and_disable() {
        let labels = CONFIGURE_FEATURES_CHOICES.map(|(label, _)| label);
        assert_eq!(labels, ["Enable all features", "Disable all features"]);
        assert_eq!(CONFIGURE_FEATURES_CHOICES[0].1, FeatureState::Enabled);
        assert_eq!(CONFIGURE_FEATURES_CHOICES[1].1, FeatureState::Disabled);
    }

    #[test]
    fn share_confirmation_mentions_what_is_uploaded() {
        assert_eq!(
            share_confirmation_message(true, "main.rs"),
            "Do you want to upload selected text to the Rust Playground and make it public?"
        );
        assert_eq!(
            share_confirmation_message(false, "main.rs"),
            "Do you want to upload main.rs to the Rust Playground and make it public?"
        );
    }

    #[test]
    fn labels_and_file_names() {
        assert_eq!(expression_label("  foo.bar  "), "foo.bar");
        assert_eq!(expression_label("match x {\n    _ => 1,\n}"), "match x {…");
        assert_eq!(new_file_name("  util.rs "), Some("util.rs".into()));
        assert_eq!(new_file_name("   "), None);
    }
}
