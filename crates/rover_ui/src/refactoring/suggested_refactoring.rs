//! Suggested refactoring popup.
//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/suggested/RsSuggestedRefactoringUI.kt

use std::ops::Range;

use anyhow::Result;
use collections::HashMap;
use editor::Editor;
use gpui::{
    App, AppContext as _, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable,
    HighlightStyle, Hsla, StyledText, Subscription, Task, WeakEntity, Window,
};
use language::{Buffer, point_from_lsp};
use lsp::Uri;
use project::Project;
use text::Bias;
use ui::{Modal, ModalFooter, ModalHeader, Section, prelude::*};
use workspace::ModalView;

use super::change_signature_modal::{
    ValidationState, render_input, render_status_banner, single_line_editor,
};
use crate::{
    RoverClient,
    actions::ApplySuggestedRefactoring,
    client::{ServerNotification, subscribe_to_server_notifications},
    editor_actions::{document_uri, show_error_toast},
    protocol::{
        self, NewParameterValue, SuggestedRefactoring, SuggestedRefactoringApplyParams,
        SuggestedRefactoringApplyResult, SuggestedRefactoringKind, SuggestedRefactoringUpdate,
    },
};

pub fn init(cx: &mut App) {
    cx.observe_new(|editor: &mut Editor, _, cx| {
        if !editor.mode().is_full() {
            return;
        }
        let Some(project) = editor.project().cloned() else {
            return;
        };
        let editor_handle = cx.entity().downgrade();
        let tracker = cx.new(|cx| SuggestionTracker::new(editor_handle, &project, cx));
        editor
            .register_action(move |_: &ApplySuggestedRefactoring, window, cx| {
                tracker.update(cx, |tracker, cx| tracker.open(window, cx));
            })
            .detach();
    })
    .detach();
}

/// The suggestions the server currently offers, at most one per document.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ActiveSuggestions {
    by_uri: HashMap<Uri, SuggestedRefactoring>,
}

impl ActiveSuggestions {
    /// Applies a `rover/suggestedRefactoring` notification, returning whether anything changed.
    pub fn update(&mut self, update: SuggestedRefactoringUpdate) -> bool {
        match update {
            SuggestedRefactoringUpdate::Suggested(suggestion) => {
                if self.by_uri.get(&suggestion.uri) == Some(&suggestion) {
                    return false;
                }
                self.by_uri.insert(suggestion.uri.clone(), suggestion);
                true
            }
            SuggestedRefactoringUpdate::Cleared(cleared) => {
                cleared.cleared && self.by_uri.remove(&cleared.uri).is_some()
            }
        }
    }

    pub fn get(&self, uri: &Uri) -> Option<&SuggestedRefactoring> {
        self.by_uri.get(uri)
    }

    pub fn is_empty(&self) -> bool {
        self.by_uri.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &SuggestedRefactoring> {
        self.by_uri.values()
    }

    /// Drops the suggestion with the given id, returning whether it was active.
    pub fn remove(&mut self, id: &str) -> bool {
        let len = self.by_uri.len();
        self.by_uri.retain(|_, suggestion| suggestion.id != id);
        self.by_uri.len() != len
    }

    /// The suggestion for the document at the cursor, or the only suggestion of the editor.
    pub fn for_cursor(&self, uri: Option<&Uri>) -> Option<&SuggestedRefactoring> {
        if let Some(suggestion) = uri.and_then(|uri| self.by_uri.get(uri)) {
            return Some(suggestion);
        }
        let mut suggestions = self.by_uri.values();
        let only = suggestions.next()?;
        suggestions.next().is_none().then_some(only)
    }
}

/// The gutter marker of a pending suggestion.
enum SuggestedRefactoringHint {}

/// Tracks the suggestions for the documents shown in one editor.
pub struct SuggestionTracker {
    editor: WeakEntity<Editor>,
    project: Entity<Project>,
    suggestions: ActiveSuggestions,
    _subscription: Subscription,
}

impl SuggestionTracker {
    fn new(editor: WeakEntity<Editor>, project: &Entity<Project>, cx: &mut Context<Self>) -> Self {
        let subscription =
            subscribe_to_server_notifications(project, cx, |this, _, notification, cx| {
                if let ServerNotification::SuggestedRefactoring(update) = notification {
                    this.handle_update(update, cx);
                }
            });
        Self {
            editor,
            project: project.clone(),
            suggestions: ActiveSuggestions::default(),
            _subscription: subscription,
        }
    }

    pub fn suggestions(&self) -> &ActiveSuggestions {
        &self.suggestions
    }

    fn handle_update(&mut self, update: SuggestedRefactoringUpdate, cx: &mut Context<Self>) {
        let uri = match &update {
            SuggestedRefactoringUpdate::Suggested(suggestion) => &suggestion.uri,
            SuggestedRefactoringUpdate::Cleared(cleared) => &cleared.uri,
        };
        let Some(editor) = self.editor.upgrade() else {
            return;
        };
        if buffer_for_uri(editor.read(cx), uri, cx).is_none() && self.suggestions.get(uri).is_none()
        {
            return;
        }
        if self.suggestions.update(update) {
            self.refresh_hints(cx);
        }
    }

    fn remove(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.suggestions.remove(id) {
            self.refresh_hints(cx);
        }
    }

    fn refresh_hints(&self, cx: &mut Context<Self>) {
        let suggestions = self.suggestions.clone();
        self.editor
            .update(cx, |editor, cx| {
                let ranges: Vec<_> = suggestions
                    .iter()
                    .filter_map(|suggestion| {
                        let buffer = buffer_for_uri(editor, &suggestion.uri, cx)?;
                        anchor_range(editor, &buffer, suggestion.range, cx)
                    })
                    .collect();
                if ranges.is_empty() {
                    editor.clear_gutter_highlights::<SuggestedRefactoringHint>(cx);
                } else {
                    editor.highlight_gutter::<SuggestedRefactoringHint>(
                        ranges,
                        |cx| cx.theme().status().info,
                        cx,
                    );
                }
            })
            .ok();
    }

    fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editor.upgrade() else {
            return;
        };
        let (workspace, active_buffer) = {
            let editor = editor.read(cx);
            (editor.workspace(), editor.active_buffer(cx))
        };
        let Some(workspace) = workspace else {
            return;
        };
        let active_uri = active_buffer
            .as_ref()
            .and_then(|buffer| document_uri(buffer.read(cx), cx));
        let Some(suggestion) = self.suggestions.for_cursor(active_uri.as_ref()).cloned() else {
            show_error_toast::<SuggestedRefactoringModal>(
                &workspace.downgrade(),
                "No suggested refactoring available",
                cx,
            );
            return;
        };
        let buffer = buffer_for_uri(editor.read(cx), &suggestion.uri, cx);
        let Some(client) = RoverClient::for_project(&self.project, buffer.as_ref(), cx) else {
            return;
        };
        let tracker = cx.entity().downgrade();
        workspace.update(cx, |workspace, cx| {
            workspace.toggle_modal(window, cx, |window, cx| {
                SuggestedRefactoringModal::new(client, suggestion, tracker, window, cx)
            })
        });
    }
}

fn buffer_for_uri(editor: &Editor, uri: &Uri, cx: &App) -> Option<Entity<Buffer>> {
    editor
        .buffer()
        .read(cx)
        .all_buffers_iter()
        .find(|buffer| document_uri(buffer.read(cx), cx).as_ref() == Some(uri))
}

fn anchor_range(
    editor: &Editor,
    buffer: &Entity<Buffer>,
    range: lsp::Range,
    cx: &App,
) -> Option<Range<multi_buffer::Anchor>> {
    let snapshot = buffer.read(cx).snapshot();
    let start = snapshot.clip_point_utf16(point_from_lsp(range.start), Bias::Left);
    let end = snapshot.clip_point_utf16(point_from_lsp(range.end), Bias::Left);
    editor
        .buffer()
        .read(cx)
        .snapshot(cx)
        .anchor_range_in_buffer(snapshot.anchor_before(start)..snapshot.anchor_after(end))
}

/// The identifiers, literals and punctuation of `text`; whitespace only separates tokens.
fn tokenize(text: &str) -> Vec<Range<usize>> {
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let mut tokens: Vec<Range<usize>> = Vec::new();
    let mut previous_is_word = false;
    for (ix, c) in text.char_indices() {
        let range = ix..ix + c.len_utf8();
        if c.is_whitespace() {
            previous_is_word = false;
            continue;
        }
        match tokens.last_mut() {
            Some(token) if previous_is_word && is_word(c) && token.end == ix => {
                token.end = range.end;
            }
            _ => tokens.push(range),
        }
        previous_is_word = is_word(c);
    }
    tokens
}

/// Merges the unmatched tokens into ranges, joining tokens separated only by whitespace.
fn changed_ranges(text: &str, tokens: &[Range<usize>], matched: &[bool]) -> Vec<Range<usize>> {
    let mut ranges: Vec<Range<usize>> = Vec::new();
    let mut extend_last = false;
    for (token, matched) in tokens.iter().zip(matched) {
        if *matched {
            extend_last = false;
            continue;
        }
        match ranges.last_mut() {
            Some(range) if extend_last && text[range.end..token.start].trim().is_empty() => {
                range.end = token.end;
            }
            _ => ranges.push(token.clone()),
        }
        extend_last = true;
    }
    ranges
}

/// The byte ranges that differ between two signatures: the removed parts of `old` and the added
/// parts of `new`. Tokens are matched by a longest common subsequence weighted by token length,
/// so that names and types take precedence over punctuation.
pub fn signature_diff(old: &str, new: &str) -> (Vec<Range<usize>>, Vec<Range<usize>>) {
    let old_tokens = tokenize(old);
    let new_tokens = tokenize(new);
    let (n, m) = (old_tokens.len(), new_tokens.len());
    let same = |i: usize, j: usize| old[old_tokens[i].clone()] == new[new_tokens[j].clone()];
    let mut weights = vec![vec![0usize; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            weights[i][j] = if same(i, j) {
                weights[i + 1][j + 1] + old_tokens[i].len()
            } else {
                weights[i + 1][j].max(weights[i][j + 1])
            };
        }
    }
    let mut old_matched = vec![false; n];
    let mut new_matched = vec![false; m];
    let (mut i, mut j) = (0, 0);
    while i < n && j < m {
        if same(i, j) && weights[i][j] == weights[i + 1][j + 1] + old_tokens[i].len() {
            old_matched[i] = true;
            new_matched[j] = true;
            i += 1;
            j += 1;
        } else if weights[i + 1][j] >= weights[i][j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    (
        changed_ranges(old, &old_tokens, &old_matched),
        changed_ranges(new, &new_tokens, &new_matched),
    )
}

/// The values typed for the parameters a changed signature adds.
#[derive(Clone, Debug, PartialEq)]
pub struct SuggestedRefactoringForm {
    pub suggestion: SuggestedRefactoring,
    pub values: Vec<String>,
}

impl SuggestedRefactoringForm {
    pub fn new(suggestion: SuggestedRefactoring) -> Self {
        let values = vec![String::new(); Self::new_parameter_count(&suggestion)];
        Self { suggestion, values }
    }

    fn new_parameter_count(suggestion: &SuggestedRefactoring) -> usize {
        match suggestion.kind {
            SuggestedRefactoringKind::ChangeSignature => suggestion.new_parameters.len(),
            SuggestedRefactoringKind::Rename => 0,
        }
    }

    pub fn headline(&self) -> &'static str {
        match self.suggestion.kind {
            SuggestedRefactoringKind::Rename => "Rename Usages",
            SuggestedRefactoringKind::ChangeSignature => "Update Usages",
        }
    }

    /// The label of the input for the call-site value of new parameter `ix`.
    pub fn parameter_label(&self, ix: usize) -> Option<String> {
        if ix >= self.values.len() {
            return None;
        }
        let parameter = self.suggestion.new_parameters.get(ix)?;
        Some(if parameter.ty.is_empty() {
            parameter.name.clone()
        } else {
            format!("{}: {}", parameter.name, parameter.ty)
        })
    }

    pub fn set_value(&mut self, ix: usize, value: &str) -> bool {
        match self.values.get_mut(ix) {
            Some(current) if current != value => {
                *current = value.to_string();
                true
            }
            _ => false,
        }
    }

    pub fn apply_params(&self) -> SuggestedRefactoringApplyParams {
        SuggestedRefactoringApplyParams {
            id: self.suggestion.id.clone(),
            new_parameter_values: self
                .suggestion
                .new_parameters
                .iter()
                .zip(&self.values)
                .map(|(parameter, value)| NewParameterValue {
                    param_name: parameter.name.clone(),
                    expression: value.trim().to_string(),
                })
                .collect(),
        }
    }
}

/// The error to show for a finished apply request, if any.
pub fn apply_error(result: &Result<SuggestedRefactoringApplyResult>) -> Option<String> {
    match result {
        Ok(result) if result.applied => None,
        Ok(result) => Some(
            result
                .error
                .clone()
                .unwrap_or_else(|| "The refactoring could not be applied".to_string()),
        ),
        Err(error) => Some(format!("Refactoring failed: {error:#}")),
    }
}

struct ValueEditor {
    editor: Entity<Editor>,
    _subscription: Subscription,
}

/// Shows how a signature changed and applies the suggested update of its usages.
pub struct SuggestedRefactoringModal {
    client: RoverClient,
    form: SuggestedRefactoringForm,
    tracker: WeakEntity<SuggestionTracker>,
    value_editors: Vec<ValueEditor>,
    apply_error: Option<String>,
    focus_handle: FocusHandle,
    apply_task: Option<Task<()>>,
}

impl SuggestedRefactoringModal {
    fn new(
        client: RoverClient,
        suggestion: SuggestedRefactoring,
        tracker: WeakEntity<SuggestionTracker>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let form = SuggestedRefactoringForm::new(suggestion);
        let value_editors = (0..form.values.len())
            .map(|ix| {
                let editor = single_line_editor("", window, cx);
                editor.update(cx, |editor, cx| {
                    editor.set_placeholder_text("Optional value", window, cx)
                });
                let subscription = cx.subscribe(&editor, move |this, editor, event, cx| {
                    if matches!(event, editor::EditorEvent::BufferEdited) {
                        let text = editor.read(cx).text(cx);
                        if this.form.set_value(ix, &text) {
                            this.apply_error = None;
                            cx.notify();
                        }
                    }
                });
                ValueEditor {
                    editor,
                    _subscription: subscription,
                }
            })
            .collect();
        Self {
            client,
            form,
            tracker,
            value_editors,
            apply_error: None,
            focus_handle: cx.focus_handle(),
            apply_task: None,
        }
    }

    pub fn form(&self) -> &SuggestedRefactoringForm {
        &self.form
    }

    fn apply(&mut self, cx: &mut Context<Self>) {
        if self.apply_task.is_some() {
            return;
        }
        let request = self
            .client
            .request::<protocol::SuggestedRefactoringApply>(self.form.apply_params(), cx);
        self.apply_task = Some(cx.spawn(async move |this, cx| {
            let result = request.await;
            this.update(cx, |this, cx| {
                this.apply_task = None;
                match apply_error(&result) {
                    None => {
                        let id = this.form.suggestion.id.clone();
                        this.tracker
                            .update(cx, |tracker, cx| tracker.remove(&id, cx))
                            .ok();
                        cx.emit(DismissEvent);
                    }
                    Some(error) => this.apply_error = Some(error),
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn confirm(&mut self, _: &menu::Confirm, _: &mut Window, cx: &mut Context<Self>) {
        self.apply(cx);
    }

    fn cancel(&mut self, _: &menu::Cancel, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(DismissEvent);
    }

    fn cancel_editor(
        &mut self,
        _: &editor::actions::Cancel,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.emit(DismissEvent);
    }

    fn render_signature(
        label: &'static str,
        text: &str,
        changed: Vec<Range<usize>>,
        background: Hsla,
        cx: &App,
    ) -> impl IntoElement {
        let highlights = changed.into_iter().map(move |range| {
            (
                range,
                HighlightStyle {
                    background_color: Some(background),
                    ..HighlightStyle::default()
                },
            )
        });
        h_flex()
            .gap_2()
            .items_start()
            .child(
                div()
                    .w(rems(2.5))
                    .child(Label::new(label).size(LabelSize::Small).color(Color::Muted)),
            )
            .child(
                div()
                    .flex_1()
                    .font_buffer(cx)
                    .text_sm()
                    .child(StyledText::new(text.to_string()).with_highlights(highlights)),
            )
    }

    fn render_diff(&self, cx: &App) -> impl IntoElement {
        let suggestion = &self.form.suggestion;
        let (removed, added) = signature_diff(&suggestion.old_signature, &suggestion.new_signature);
        let status = cx.theme().status();
        v_flex()
            .gap_1()
            .p_2()
            .rounded_md()
            .border_1()
            .border_color(cx.theme().colors().border_variant)
            .bg(cx.theme().colors().editor_background)
            .child(Self::render_signature(
                "Old",
                &suggestion.old_signature,
                removed,
                status.deleted_background,
                cx,
            ))
            .child(Self::render_signature(
                "New",
                &suggestion.new_signature,
                added,
                status.created_background,
                cx,
            ))
    }

    fn render_values(&self, cx: &App) -> impl IntoElement {
        v_flex()
            .gap_1()
            .child(
                Label::new("Add values for new parameters:")
                    .size(LabelSize::Small)
                    .color(Color::Muted),
            )
            .children(self.value_editors.iter().enumerate().map(|(ix, value)| {
                h_flex()
                    .gap_2()
                    .child(
                        div().w(rems(10.)).child(
                            Label::new(self.form.parameter_label(ix).unwrap_or_default())
                                .buffer_font(cx)
                                .size(LabelSize::Small)
                                .truncate(),
                        ),
                    )
                    .child(div().flex_1().child(render_input(&value.editor, true, cx)))
            }))
    }
}

impl EventEmitter<DismissEvent> for SuggestedRefactoringModal {}
impl ModalView for SuggestedRefactoringModal {}

impl Focusable for SuggestedRefactoringModal {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.value_editors
            .first()
            .map(|value| value.editor.focus_handle(cx))
            .unwrap_or_else(|| self.focus_handle.clone())
    }
}

impl Render for SuggestedRefactoringModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let section = Section::new().child(
            v_flex()
                .gap_3()
                .child(Label::new(self.form.suggestion.label.clone()))
                .child(self.render_diff(cx))
                .when(!self.value_editors.is_empty(), |this| {
                    this.child(self.render_values(cx))
                })
                .children(render_status_banner(
                    &ValidationState::valid(),
                    self.apply_error.as_deref(),
                )),
        );
        let footer = ModalFooter::new().end_slot(
            h_flex()
                .gap_1()
                .child(
                    Button::new("suggested-refactoring-cancel", "Cancel").on_click(
                        cx.listener(|this, _, window, cx| this.cancel(&menu::Cancel, window, cx)),
                    ),
                )
                .child(
                    Button::new("suggested-refactoring-apply", "Apply Refactoring")
                        .style(ButtonStyle::Filled)
                        .disabled(self.apply_task.is_some())
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.confirm(&menu::Confirm, window, cx)
                        })),
                ),
        );
        v_flex()
            .key_context("SuggestedRefactoringModal")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::confirm))
            .on_action(cx.listener(Self::cancel))
            .on_action(cx.listener(Self::cancel_editor))
            .elevation_3(cx)
            .w(rems(36.))
            .child(
                Modal::new("suggested-refactoring", None)
                    .header(ModalHeader::new().headline(self.form.headline()))
                    .section(section)
                    .footer(footer),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{NewParameter, SuggestedRefactoringCleared};
    use serde_json::json;

    fn uri(path: &str) -> Uri {
        Uri::from_file_path(path).unwrap()
    }

    fn suggestion(path: &str, id: &str) -> SuggestedRefactoring {
        SuggestedRefactoring {
            uri: uri(path),
            range: lsp::Range::new(lsp::Position::new(0, 3), lsp::Position::new(0, 6)),
            id: id.into(),
            kind: SuggestedRefactoringKind::ChangeSignature,
            label: "Update usages of 'foo' to reflect signature change".into(),
            old_signature: "fn foo(a: i32)".into(),
            new_signature: "fn foo(a: i32, b: String, c: bool)".into(),
            new_parameters: vec![
                NewParameter {
                    name: "b".into(),
                    ty: "String".into(),
                },
                NewParameter {
                    name: "c".into(),
                    ty: "bool".into(),
                },
            ],
        }
    }

    #[test]
    fn suggested_refactoring_tracks_notifications() {
        let mut active = ActiveSuggestions::default();
        let first = suggestion("/p/src/lib.rs", "1");
        assert!(active.update(SuggestedRefactoringUpdate::Suggested(first.clone())));
        assert!(!active.update(SuggestedRefactoringUpdate::Suggested(first)));
        let replaced = suggestion("/p/src/lib.rs", "2");
        assert!(active.update(SuggestedRefactoringUpdate::Suggested(replaced.clone())));
        assert_eq!(active.get(&uri("/p/src/lib.rs")), Some(&replaced));

        let other = suggestion("/p/src/main.rs", "3");
        active.update(SuggestedRefactoringUpdate::Suggested(other.clone()));
        assert_eq!(
            active.for_cursor(Some(&uri("/p/src/main.rs"))),
            Some(&other)
        );
        assert_eq!(active.for_cursor(None), None);

        assert!(!active.update(SuggestedRefactoringUpdate::Cleared(
            SuggestedRefactoringCleared {
                uri: uri("/p/src/main.rs"),
                cleared: false,
            }
        )));
        assert!(active.update(SuggestedRefactoringUpdate::Cleared(
            SuggestedRefactoringCleared {
                uri: uri("/p/src/main.rs"),
                cleared: true,
            }
        )));
        assert_eq!(
            active.for_cursor(Some(&uri("/p/src/other.rs"))),
            Some(&replaced)
        );

        assert!(!active.remove("1"));
        assert!(active.remove("2"));
        assert!(active.is_empty());
    }

    #[test]
    fn suggested_refactoring_parses_notification() {
        let update: SuggestedRefactoringUpdate = serde_json::from_value(json!({
            "uri": "file:///p/src/lib.rs",
            "range": { "start": { "line": 0, "character": 3 }, "end": { "line": 0, "character": 6 } },
            "id": "7",
            "kind": "rename",
            "label": "Rename usages of 'foo' to 'bar'",
            "oldSignature": "foo",
            "newSignature": "bar",
            "newParameters": [],
        }))
        .unwrap();
        let mut active = ActiveSuggestions::default();
        assert!(active.update(update));
        let form =
            SuggestedRefactoringForm::new(active.get(&uri("/p/src/lib.rs")).unwrap().clone());
        assert_eq!(form.headline(), "Rename Usages");
        assert!(form.values.is_empty());
        assert_eq!(
            serde_json::to_value(form.apply_params()).unwrap(),
            json!({ "id": "7", "newParameterValues": [] })
        );

        let cleared: SuggestedRefactoringUpdate =
            serde_json::from_value(json!({ "uri": "file:///p/src/lib.rs", "cleared": true }))
                .unwrap();
        assert!(active.update(cleared));
        assert!(active.is_empty());
    }

    #[test]
    fn suggested_refactoring_payload_assembly() {
        let mut form = SuggestedRefactoringForm::new(suggestion("/p/src/lib.rs", "9"));
        assert_eq!(form.headline(), "Update Usages");
        assert_eq!(form.values.len(), 2);
        assert_eq!(form.parameter_label(0).as_deref(), Some("b: String"));
        assert_eq!(form.parameter_label(2), None);
        assert!(form.set_value(0, " String::new() "));
        assert!(!form.set_value(0, " String::new() "));
        assert!(!form.set_value(5, "x"));
        assert_eq!(
            serde_json::to_value(form.apply_params()).unwrap(),
            json!({
                "id": "9",
                "newParameterValues": [
                    { "paramName": "b", "expression": "String::new()" },
                    { "paramName": "c", "expression": "" },
                ],
            })
        );

        let mut rename = suggestion("/p/src/lib.rs", "10");
        rename.kind = SuggestedRefactoringKind::Rename;
        let form = SuggestedRefactoringForm::new(rename);
        assert!(form.values.is_empty());
        assert!(form.apply_params().new_parameter_values.is_empty());
    }

    #[test]
    fn suggested_refactoring_apply_errors() {
        assert_eq!(
            apply_error(&Ok(SuggestedRefactoringApplyResult {
                applied: true,
                error: None
            })),
            None
        );
        assert_eq!(
            apply_error(&Ok(SuggestedRefactoringApplyResult {
                applied: false,
                error: Some("Declaration changed".into()),
            }))
            .as_deref(),
            Some("Declaration changed")
        );
        assert!(
            apply_error(&Err(anyhow::anyhow!("timeout")))
                .unwrap()
                .contains("timeout")
        );
    }

    fn slices<'a>(text: &'a str, ranges: &[Range<usize>]) -> Vec<&'a str> {
        ranges.iter().map(|range| &text[range.clone()]).collect()
    }

    #[test]
    fn suggested_refactoring_signature_diff() {
        let old = "fn foo(a: i32)";
        let new = "fn foo(a: i32, b: String)";
        let (removed, added) = signature_diff(old, new);
        assert!(removed.is_empty());
        assert_eq!(slices(new, &added), [", b: String"]);

        let old = "fn foo(a: i32, b: u8) -> bool";
        let new = "fn bar(b: u8, a: i64)";
        let (removed, added) = signature_diff(old, new);
        assert_eq!(slices(old, &removed), ["foo", "a: i32,", "-> bool"]);
        assert_eq!(slices(new, &added), ["bar", ", a: i64"]);

        let (removed, added) = signature_diff("fn f()", "fn f()");
        assert!(removed.is_empty() && added.is_empty());
        let (removed, added) = signature_diff("fn  f()", "fn f()");
        assert!(removed.is_empty() && added.is_empty());
    }
}
