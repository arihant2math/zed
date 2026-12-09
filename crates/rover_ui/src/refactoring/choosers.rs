//! Expression, occurrence, scope and function choosers for the introduce refactorings, and the
//! in-place rename of the introduced binding.
//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/extraxtExpressionUi.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/introduceConstant/ui.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/introduceParameter/ui.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/RsInPlaceVariableIntroducer.kt

use std::sync::Arc;

use anyhow::Result;
use editor::{Editor, HighlightKey};
use gpui::{
    App, AsyncWindowContext, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable,
    PromptLevel, Subscription, Task, WeakEntity, Window,
};
use language::{Buffer, point_from_lsp};
use lsp::{Location, Uri};
use picker::{Picker, PickerDelegate};
use text::Bias;
use ui::{ListItem, ListItemSpacing, prelude::*};
use workspace::{DismissDecision, ModalView, OpenOptions, Workspace};

use crate::{
    RoverClient,
    editor_actions::{document_uri, select_lsp_ranges, show_error_toast},
    protocol::{
        self, ChooserCandidate, ExpressionChooserData, ExpressionChooserInput,
        ExpressionChooserStep, RefactoringApplyParams, RefactoringApplyResult,
        RefactoringApplyStatus, RefactoringPrepareData, RefactoringUserInput,
    },
};

const MAX_LABEL_CHARS: usize = 80;

/// The popup title used when the server does not provide one.
pub fn default_title(step: ExpressionChooserStep) -> &'static str {
    match step {
        ExpressionChooserStep::TargetExpression => "Expressions",
        ExpressionChooserStep::Occurrences => "Multiple occurrences found",
        ExpressionChooserStep::Scope => "Choose scope to introduce constant",
        ExpressionChooserStep::EnclosingFunction => "Introduce Parameter to Method",
    }
}

pub fn chooser_title(data: &ExpressionChooserData) -> SharedString {
    if data.title.trim().is_empty() {
        default_title(data.step).into()
    } else {
        data.title.clone().into()
    }
}

/// The first line of a candidate label, shortened to fit in the popup.
pub fn candidate_label(label: &str) -> String {
    let mut lines = label.lines();
    let first_line = lines.next().unwrap_or_default().trim_end();
    let mut result: String = first_line.chars().take(MAX_LABEL_CHARS).collect();
    if result.len() < first_line.len() || lines.next().is_some() {
        result.push('…');
    }
    result
}

/// The candidate chosen without asking: a lone target expression, occurrence or enclosing
/// function needs no popup, while the constant scope is always confirmed by the user.
pub fn auto_choice(data: &ExpressionChooserData) -> Option<u32> {
    match (data.step, data.candidates.as_slice()) {
        (ExpressionChooserStep::Scope, _) => None,
        (_, [candidate]) => Some(candidate.id),
        _ => None,
    }
}

/// What happens after the server answered the choice made in a chooser step.
#[derive(Clone, Debug, PartialEq)]
pub enum ChooserOutcome {
    /// The server asked for another choice, now held by the flow.
    NextStep,
    Applied(Option<SelectionHandoff>),
    Conflicts(Vec<String>),
    Failed(String),
}

/// The state of a chain of chooser steps within one refactoring session.
#[derive(Clone, Debug, PartialEq)]
pub struct ChooserFlow {
    session_id: String,
    step: ExpressionChooserData,
    choices: Vec<(ExpressionChooserStep, u32)>,
}

impl ChooserFlow {
    pub fn new(session_id: String, step: ExpressionChooserData) -> Self {
        Self {
            session_id,
            step,
            choices: Vec::new(),
        }
    }

    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    pub fn step(&self) -> &ExpressionChooserData {
        &self.step
    }

    /// The choices made so far, oldest first.
    pub fn choices(&self) -> &[(ExpressionChooserStep, u32)] {
        &self.choices
    }

    pub fn auto_choice(&self) -> Option<u32> {
        auto_choice(&self.step)
    }

    /// Records the choice of candidate `id` for the current step and returns the request that
    /// submits it, or `None` if `id` is not a candidate of this step.
    pub fn choose(&mut self, id: u32) -> Option<RefactoringApplyParams> {
        if !self
            .step
            .candidates
            .iter()
            .any(|candidate| candidate.id == id)
        {
            return None;
        }
        self.choices.push((self.step.step, id));
        Some(self.apply_params(id, false))
    }

    /// The request that resubmits the latest choice, ignoring the reported conflicts.
    pub fn force_params(&self) -> Option<RefactoringApplyParams> {
        let &(_, id) = self.choices.last()?;
        Some(self.apply_params(id, true))
    }

    fn apply_params(&self, id: u32, force_ignore_conflicts: bool) -> RefactoringApplyParams {
        RefactoringApplyParams {
            session_id: self.session_id.clone(),
            input: RefactoringUserInput::ExpressionChooser(ExpressionChooserInput { selected: id }),
            force_ignore_conflicts,
        }
    }

    pub fn advance(&mut self, result: Result<RefactoringApplyResult>) -> ChooserOutcome {
        let result = match result {
            Ok(result) => result,
            Err(error) => return ChooserOutcome::Failed(format!("Refactoring failed: {error:#}")),
        };
        match result.status {
            RefactoringApplyStatus::Applied => ChooserOutcome::Applied(SelectionHandoff::new(
                result.next_selection.as_ref(),
                &result.linked_edit_ranges,
            )),
            RefactoringApplyStatus::NeedsStep => match result.next_step {
                Some(RefactoringPrepareData::ExpressionChooser(step)) => {
                    self.step = step;
                    ChooserOutcome::NextStep
                }
                _ => ChooserOutcome::Failed(
                    "The refactoring requested an unsupported additional step".to_string(),
                ),
            },
            RefactoringApplyStatus::Conflicts => ChooserOutcome::Conflicts(result.conflicts),
            RefactoringApplyStatus::Error => ChooserOutcome::Failed(
                result
                    .error
                    .unwrap_or_else(|| "Refactoring failed".to_string()),
            ),
        }
    }
}

/// Where the cursor goes after a refactoring: the introduced binding, selected together with all
/// its usages so that typing renames them in place.
#[derive(Clone, Debug, PartialEq)]
pub struct SelectionHandoff {
    pub uri: Uri,
    /// The ranges to select; the primary selection comes last.
    pub ranges: Vec<lsp::Range>,
}

impl SelectionHandoff {
    pub fn new(
        next_selection: Option<&Location>,
        linked_edit_ranges: &[lsp::Range],
    ) -> Option<Self> {
        let primary = next_selection?;
        let mut ranges: Vec<lsp::Range> = Vec::with_capacity(linked_edit_ranges.len() + 1);
        for range in linked_edit_ranges {
            if *range != primary.range && !ranges.contains(range) {
                ranges.push(*range);
            }
        }
        ranges.push(primary.range);
        Some(Self {
            uri: primary.uri.clone(),
            ranges,
        })
    }

    pub fn from_result(result: &RefactoringApplyResult) -> Option<Self> {
        Self::new(result.next_selection.as_ref(), &result.linked_edit_ranges)
    }
}

fn buffer_for_uri(editor: &Editor, uri: &Uri, cx: &App) -> Option<Entity<Buffer>> {
    editor
        .buffer()
        .read(cx)
        .all_buffers_iter()
        .find(|buffer| document_uri(buffer.read(cx), cx).as_ref() == Some(uri))
}

fn select_in_editor(
    editor: &Entity<Editor>,
    handoff: &SelectionHandoff,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    editor.update(cx, |editor, cx| {
        let Some(buffer) = buffer_for_uri(editor, &handoff.uri, cx) else {
            return false;
        };
        select_lsp_ranges(editor, &buffer, &handoff.ranges, window, cx);
        window.focus(&editor.focus_handle(cx), cx);
        true
    })
}

/// Moves the selection to the binding the refactoring introduced and puts a cursor on each of
/// its usages, preferring `editor` when it shows the document.
pub fn hand_off_selection(
    workspace: WeakEntity<Workspace>,
    editor: Option<WeakEntity<Editor>>,
    handoff: SelectionHandoff,
    window: &mut Window,
    cx: &mut App,
) {
    if let Some(editor) = editor.and_then(|editor| editor.upgrade())
        && select_in_editor(&editor, &handoff, window, cx)
    {
        return;
    }
    let Ok(path) = handoff.uri.to_file_path() else {
        return;
    };
    let Ok(open) = workspace.update(cx, |workspace, cx| {
        workspace.open_abs_path(path, OpenOptions::default(), window, cx)
    }) else {
        return;
    };
    window
        .spawn(cx, async move |cx| {
            let item = open.await?;
            cx.update(|window, cx| {
                if let Some(editor) = item.act_as::<Editor>(cx) {
                    select_in_editor(&editor, &handoff, window, cx);
                }
            })?;
            anyhow::Ok(())
        })
        .detach_and_log_err(cx);
}

/// Highlights the code a chooser candidate refers to in the editor the refactoring started from.
#[derive(Clone)]
struct CandidateHighlighter {
    editor: WeakEntity<Editor>,
    buffer: Entity<Buffer>,
}

impl CandidateHighlighter {
    fn highlight(&self, range: Option<lsp::Range>, cx: &mut App) {
        let Some(range) = range else {
            self.clear(cx);
            return;
        };
        let buffer = self.buffer.clone();
        self.editor
            .update(cx, |editor, cx| {
                let snapshot = buffer.read(cx).snapshot();
                let start = snapshot.clip_point_utf16(point_from_lsp(range.start), Bias::Left);
                let end = snapshot.clip_point_utf16(point_from_lsp(range.end), Bias::Left);
                let Some(range) = editor
                    .buffer()
                    .read(cx)
                    .snapshot(cx)
                    .anchor_range_in_buffer(
                        snapshot.anchor_before(start)..snapshot.anchor_after(end),
                    )
                else {
                    editor.clear_background_highlights(HighlightKey::PickerPreview, cx);
                    return;
                };
                editor.highlight_background(
                    HighlightKey::PickerPreview,
                    &[range],
                    |_, theme| theme.colors().search_match_background,
                    cx,
                );
            })
            .ok();
    }

    fn clear(&self, cx: &mut App) {
        self.editor
            .update(cx, |editor, cx| {
                editor.clear_background_highlights(HighlightKey::PickerPreview, cx);
            })
            .ok();
    }
}

type ChoiceCallback = Box<dyn FnOnce(u32, &mut Window, &mut App)>;

pub struct ExpressionChooserDelegate {
    title: SharedString,
    candidates: Vec<ChooserCandidate>,
    selected_index: usize,
    highlighter: CandidateHighlighter,
    on_confirm: Option<ChoiceCallback>,
}

impl ExpressionChooserDelegate {
    fn highlight_selected(&self, cx: &mut App) {
        let range = self
            .candidates
            .get(self.selected_index)
            .and_then(|candidate| candidate.highlight_range);
        self.highlighter.highlight(range, cx);
    }
}

impl PickerDelegate for ExpressionChooserDelegate {
    type ListItem = ListItem;

    fn name() -> &'static str {
        "rover expression chooser"
    }

    fn match_count(&self) -> usize {
        self.candidates.len()
    }

    fn selected_index(&self) -> usize {
        self.selected_index
    }

    fn set_selected_index(
        &mut self,
        ix: usize,
        _window: &mut Window,
        cx: &mut Context<Picker<Self>>,
    ) {
        self.selected_index = ix.min(self.candidates.len().saturating_sub(1));
        self.highlight_selected(cx);
    }

    fn placeholder_text(&self, _window: &mut Window, _cx: &mut App) -> Arc<str> {
        self.title.as_ref().into()
    }

    fn update_matches(
        &mut self,
        _query: String,
        _window: &mut Window,
        cx: &mut Context<Picker<Self>>,
    ) -> Task<()> {
        self.highlight_selected(cx);
        Task::ready(())
    }

    fn confirm(&mut self, _secondary: bool, window: &mut Window, cx: &mut Context<Picker<Self>>) {
        let Some(id) = self
            .candidates
            .get(self.selected_index)
            .map(|candidate| candidate.id)
        else {
            return;
        };
        self.highlighter.clear(cx);
        cx.emit(DismissEvent);
        if let Some(on_confirm) = self.on_confirm.take() {
            window.defer(cx, move |window, cx| on_confirm(id, window, cx));
        }
    }

    fn dismissed(&mut self, _window: &mut Window, cx: &mut Context<Picker<Self>>) {
        self.highlighter.clear(cx);
        cx.emit(DismissEvent);
    }

    fn render_header(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Picker<Self>>,
    ) -> Option<AnyElement> {
        Some(
            div()
                .px_2()
                .pt_2()
                .pb_1()
                .child(
                    Label::new(self.title.clone())
                        .size(LabelSize::Small)
                        .color(Color::Muted),
                )
                .into_any_element(),
        )
    }

    fn render_match(
        &self,
        ix: usize,
        selected: bool,
        _window: &mut Window,
        cx: &mut Context<Picker<Self>>,
    ) -> Option<Self::ListItem> {
        let candidate = self.candidates.get(ix)?;
        Some(
            ListItem::new(ix)
                .inset(true)
                .spacing(ListItemSpacing::Sparse)
                .toggle_state(selected)
                .child(Label::new(candidate_label(&candidate.label)).buffer_font(cx)),
        )
    }
}

/// A popup listing the candidates of one chooser step; moving through the list highlights the
/// code of the focused candidate.
pub struct ExpressionChooserPopover {
    picker: Entity<Picker<ExpressionChooserDelegate>>,
    _subscription: Subscription,
}

impl ExpressionChooserPopover {
    fn new(
        delegate: ExpressionChooserDelegate,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let picker = cx.new(|cx| {
            Picker::nonsearchable_uniform_list(delegate, window, cx)
                .popover()
                .initial_width(rems(28.))
        });
        picker.update(cx, |picker, cx| picker.delegate.highlight_selected(cx));
        let subscription = cx.subscribe(&picker, |_, _, _: &DismissEvent, cx| {
            cx.emit(DismissEvent);
        });
        Self {
            picker,
            _subscription: subscription,
        }
    }

    /// Starts the chooser steps of an introduce refactoring prepared in `editor`.
    pub fn show(
        workspace: &mut Workspace,
        client: RoverClient,
        session_id: String,
        data: ExpressionChooserData,
        editor: Entity<Editor>,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        let Some(buffer) = editor.read(cx).active_buffer(cx) else {
            return;
        };
        let session = ChooserSession {
            workspace: workspace.weak_handle(),
            client,
            highlighter: CandidateHighlighter {
                editor: editor.downgrade(),
                buffer,
            },
        };
        let flow = ChooserFlow::new(session_id, data);
        window.defer(cx, move |window, cx| session.run_step(flow, window, cx));
    }
}

impl EventEmitter<DismissEvent> for ExpressionChooserPopover {}

impl ModalView for ExpressionChooserPopover {
    fn on_before_dismiss(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> DismissDecision {
        self.picker
            .update(cx, |picker, cx| picker.delegate.highlighter.clear(cx));
        DismissDecision::Dismiss(true)
    }
}

impl Focusable for ExpressionChooserPopover {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.picker.focus_handle(cx)
    }
}

impl Render for ExpressionChooserPopover {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .key_context("ExpressionChooserPopover")
            .w(rems(28.))
            .child(self.picker.clone())
    }
}

/// Drives the chooser steps of one refactoring session.
#[derive(Clone)]
struct ChooserSession {
    workspace: WeakEntity<Workspace>,
    client: RoverClient,
    highlighter: CandidateHighlighter,
}

impl ChooserSession {
    fn run_step(self, flow: ChooserFlow, window: &mut Window, cx: &mut App) {
        if flow.step().candidates.is_empty() {
            show_error_toast::<ExpressionChooserPopover>(
                &self.workspace,
                "Nothing to choose from",
                cx,
            );
            return;
        }
        if let Some(id) = flow.auto_choice() {
            self.submit(flow, id, window, cx);
            return;
        }
        let delegate = ExpressionChooserDelegate {
            title: chooser_title(flow.step()),
            candidates: flow.step().candidates.clone(),
            selected_index: 0,
            highlighter: self.highlighter.clone(),
            on_confirm: Some(Box::new({
                let session = self.clone();
                move |id, window, cx| session.submit(flow, id, window, cx)
            })),
        };
        self.workspace
            .update(cx, |workspace, cx| {
                workspace.toggle_modal(window, cx, |window, cx| {
                    ExpressionChooserPopover::new(delegate, window, cx)
                });
            })
            .ok();
    }

    fn submit(self, mut flow: ChooserFlow, id: u32, window: &mut Window, cx: &mut App) {
        let Some(params) = flow.choose(id) else {
            return;
        };
        self.send(flow, params, window, cx);
    }

    fn send(
        self,
        flow: ChooserFlow,
        params: RefactoringApplyParams,
        window: &mut Window,
        cx: &mut App,
    ) {
        let request = self
            .client
            .request::<protocol::RefactoringApply>(params, cx);
        window
            .spawn(cx, async move |cx| {
                self.finish(flow, request.await, cx).await
            })
            .detach_and_log_err(cx);
    }

    async fn finish(
        self,
        mut flow: ChooserFlow,
        result: Result<RefactoringApplyResult>,
        cx: &mut AsyncWindowContext,
    ) -> Result<()> {
        match flow.advance(result) {
            ChooserOutcome::NextStep => {
                cx.update(|window, cx| self.run_step(flow, window, cx))?;
            }
            ChooserOutcome::Applied(handoff) => {
                if let Some(handoff) = handoff {
                    cx.update(|window, cx| {
                        hand_off_selection(
                            self.workspace.clone(),
                            Some(self.highlighter.editor.clone()),
                            handoff,
                            window,
                            cx,
                        )
                    })?;
                }
            }
            ChooserOutcome::Conflicts(conflicts) => {
                let detail = conflicts.join("\n");
                let answer = cx.update(|window, cx| {
                    window.prompt(
                        PromptLevel::Warning,
                        "Problems Detected",
                        Some(&detail),
                        &["Continue", "Cancel"],
                        cx,
                    )
                })?;
                if answer.await.ok() == Some(0)
                    && let Some(params) = flow.force_params()
                {
                    cx.update(|window, cx| self.send(flow, params, window, cx))?;
                }
            }
            ChooserOutcome::Failed(error) => {
                cx.update(|_, cx| {
                    show_error_toast::<ExpressionChooserPopover>(&self.workspace, error, cx)
                })?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn range(line: u32, start: u32, end: u32) -> lsp::Range {
        lsp::Range::new(
            lsp::Position::new(line, start),
            lsp::Position::new(line, end),
        )
    }

    fn candidate(id: u32, label: &str) -> ChooserCandidate {
        ChooserCandidate {
            id,
            label: label.into(),
            highlight_range: Some(range(1, id, id + 1)),
        }
    }

    fn step(
        step: ExpressionChooserStep,
        candidates: Vec<ChooserCandidate>,
    ) -> ExpressionChooserData {
        ExpressionChooserData {
            step,
            title: String::new(),
            candidates,
        }
    }

    fn uri() -> Uri {
        Uri::from_file_path("/project/src/main.rs").unwrap()
    }

    fn result(status: RefactoringApplyStatus) -> RefactoringApplyResult {
        RefactoringApplyResult {
            status,
            next_step: None,
            conflicts: Vec::new(),
            next_selection: None,
            linked_edit_ranges: Vec::new(),
            error: None,
        }
    }

    #[test]
    fn choosers_titles_and_labels() {
        let data = step(ExpressionChooserStep::Scope, vec![candidate(0, "file")]);
        assert_eq!(chooser_title(&data), "Choose scope to introduce constant");
        let data = ExpressionChooserData {
            title: "Expressions".into(),
            ..data
        };
        assert_eq!(chooser_title(&data), "Expressions");
        assert_eq!(
            default_title(ExpressionChooserStep::EnclosingFunction),
            "Introduce Parameter to Method"
        );
        assert_eq!(candidate_label("a + b"), "a + b");
        assert_eq!(candidate_label("foo(\n    a,\n)"), "foo(…");
        let long = "x".repeat(MAX_LABEL_CHARS + 5);
        assert_eq!(candidate_label(&long).chars().count(), MAX_LABEL_CHARS + 1);
    }

    #[test]
    fn choosers_auto_choice() {
        let single = |kind| step(kind, vec![candidate(4, "a")]);
        assert_eq!(
            auto_choice(&single(ExpressionChooserStep::TargetExpression)),
            Some(4)
        );
        assert_eq!(
            auto_choice(&single(ExpressionChooserStep::Occurrences)),
            Some(4)
        );
        assert_eq!(
            auto_choice(&single(ExpressionChooserStep::EnclosingFunction)),
            Some(4)
        );
        assert_eq!(auto_choice(&single(ExpressionChooserStep::Scope)), None);
        let many = step(
            ExpressionChooserStep::TargetExpression,
            vec![candidate(0, "a"), candidate(1, "a + b")],
        );
        assert_eq!(auto_choice(&many), None);
    }

    #[test]
    fn choosers_multi_step_flow() {
        let mut flow = ChooserFlow::new(
            "s-1".into(),
            step(
                ExpressionChooserStep::TargetExpression,
                vec![
                    candidate(0, "a"),
                    candidate(1, "a + b"),
                    candidate(2, "foo(a + b)"),
                ],
            ),
        );
        assert_eq!(flow.choose(9), None);
        assert!(flow.choices().is_empty());

        let params = flow.choose(1).unwrap();
        assert_eq!(
            serde_json::to_value(&params).unwrap(),
            json!({
                "sessionId": "s-1",
                "input": { "kind": "expressionChooser", "selected": 1 },
                "forceIgnoreConflicts": false,
            })
        );

        let occurrences = step(
            ExpressionChooserStep::Occurrences,
            vec![
                candidate(0, "Replace this occurrence only"),
                candidate(1, "Replace all 3 occurrences"),
            ],
        );
        let outcome = flow.advance(Ok(RefactoringApplyResult {
            next_step: Some(RefactoringPrepareData::ExpressionChooser(
                occurrences.clone(),
            )),
            ..result(RefactoringApplyStatus::NeedsStep)
        }));
        assert_eq!(outcome, ChooserOutcome::NextStep);
        assert_eq!(flow.step(), &occurrences);
        assert_eq!(flow.session_id(), "s-1");

        flow.choose(1).unwrap();
        let scope = step(
            ExpressionChooserStep::Scope,
            vec![candidate(0, "fn main"), candidate(1, "file")],
        );
        flow.advance(Ok(RefactoringApplyResult {
            next_step: Some(RefactoringPrepareData::ExpressionChooser(scope)),
            ..result(RefactoringApplyStatus::NeedsStep)
        }));
        assert_eq!(flow.step().step, ExpressionChooserStep::Scope);
        assert_eq!(flow.auto_choice(), None);
        flow.choose(1).unwrap();
        assert_eq!(
            flow.choices(),
            [
                (ExpressionChooserStep::TargetExpression, 1),
                (ExpressionChooserStep::Occurrences, 1),
                (ExpressionChooserStep::Scope, 1),
            ]
        );

        let outcome = flow.advance(Ok(RefactoringApplyResult {
            conflicts: vec!["`X` is already defined".into()],
            ..result(RefactoringApplyStatus::Conflicts)
        }));
        assert_eq!(
            outcome,
            ChooserOutcome::Conflicts(vec!["`X` is already defined".into()])
        );
        let forced = flow.force_params().unwrap();
        assert!(forced.force_ignore_conflicts);
        assert_eq!(
            forced.input,
            RefactoringUserInput::ExpressionChooser(ExpressionChooserInput { selected: 1 })
        );

        let selection = Location::new(uri(), range(2, 8, 9));
        let outcome = flow.advance(Ok(RefactoringApplyResult {
            next_selection: Some(selection),
            linked_edit_ranges: vec![range(2, 8, 9), range(3, 4, 5)],
            ..result(RefactoringApplyStatus::Applied)
        }));
        assert_eq!(
            outcome,
            ChooserOutcome::Applied(Some(SelectionHandoff {
                uri: uri(),
                ranges: vec![range(3, 4, 5), range(2, 8, 9)],
            }))
        );
    }

    #[test]
    fn choosers_failures() {
        let mut flow = ChooserFlow::new(
            "s".into(),
            step(
                ExpressionChooserStep::EnclosingFunction,
                vec![candidate(0, "fn f")],
            ),
        );
        assert_eq!(flow.force_params(), None);
        flow.choose(0).unwrap();
        assert_eq!(
            flow.advance(Ok(RefactoringApplyResult {
                error: Some("Cannot introduce parameter".into()),
                ..result(RefactoringApplyStatus::Error)
            })),
            ChooserOutcome::Failed("Cannot introduce parameter".into())
        );
        assert!(matches!(
            flow.advance(Ok(result(RefactoringApplyStatus::NeedsStep))),
            ChooserOutcome::Failed(_)
        ));
        assert!(matches!(
            flow.advance(Err(anyhow::anyhow!("server crashed"))),
            ChooserOutcome::Failed(message) if message.contains("server crashed")
        ));
        assert_eq!(
            flow.advance(Ok(result(RefactoringApplyStatus::Applied))),
            ChooserOutcome::Applied(None)
        );
    }

    #[test]
    fn choosers_selection_handoff() {
        assert_eq!(SelectionHandoff::new(None, &[range(0, 0, 1)]), None);
        let selection = Location::new(uri(), range(5, 8, 11));
        let handoff = SelectionHandoff::new(Some(&selection), &[]).unwrap();
        assert_eq!(handoff.ranges, [range(5, 8, 11)]);

        let applied: RefactoringApplyResult = serde_json::from_value(json!({
            "status": "applied",
            "nextSelection": {
                "uri": "file:///project/src/main.rs",
                "range": { "start": { "line": 5, "character": 8 }, "end": { "line": 5, "character": 11 } },
            },
            "linkedEditRanges": [
                { "start": { "line": 6, "character": 4 }, "end": { "line": 6, "character": 7 } },
                { "start": { "line": 6, "character": 4 }, "end": { "line": 6, "character": 7 } },
                { "start": { "line": 5, "character": 8 }, "end": { "line": 5, "character": 11 } },
            ],
        }))
        .unwrap();
        let handoff = SelectionHandoff::from_result(&applied).unwrap();
        assert_eq!(handoff.uri, uri());
        assert_eq!(handoff.ranges, [range(6, 4, 7), range(5, 8, 11)]);
    }
}
