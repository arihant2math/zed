//! Structural search and replace modal.

use std::{ops::Range, sync::Arc};

use editor::Editor;
use gpui::{
    App, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable, Subscription, Task,
    UniformListScrollHandle, WeakEntity, Window, uniform_list,
};
use language::LanguageRegistry;
use lsp::{TextDocumentIdentifier, Uri};
use project::Project;
use ui::{
    Checkbox, ContextMenu, DropdownMenu, DropdownStyle, IconPosition, ListItem, ListItemSpacing,
    Modal, ModalFooter, ModalHeader, Section, ToggleButtonGroup, ToggleButtonGroupStyle,
    ToggleButtonSimple, ToggleState, WithScrollbar, prelude::*,
};
use util::ResultExt as _;
use workspace::{ModalView, OpenOptions, Toast, Workspace, notifications::NotificationId};

use crate::{
    RoverClient,
    actions::StructuralSearchReplace,
    editor_actions::{document_uri, select_lsp_ranges},
    new_crate_modal::{render_field, render_input, show_server_missing_toast},
    protocol::{
        EmptyParams, SsrMatch, SsrPredefined, SsrReplace, SsrReplaceParams, SsrScope, SsrSearch,
        SsrSearchParams, SsrTemplate,
    },
};

const RUST_LANGUAGE_NAME: &str = "Rust";
const PATTERN_MIN_LINES: usize = 3;
const PATTERN_MAX_LINES: usize = 8;

pub fn init(cx: &mut App) {
    cx.observe_new(|workspace: &mut Workspace, _, _| {
        workspace.register_action(|workspace, _: &StructuralSearchReplace, window, cx| {
            show_structural_search_replace(workspace, window, cx);
        });
    })
    .detach();
}

/// Opens the Structural Search and Replace modal for the workspace's `rover` server.
pub fn show_structural_search_replace(
    workspace: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    let Some(client) = RoverClient::for_workspace(workspace, cx) else {
        show_server_missing_toast::<StructuralSearchReplaceModal>(workspace, cx);
        return;
    };
    let current_file = workspace
        .active_item_as::<Editor>(cx)
        .and_then(|editor| editor.read(cx).active_buffer(cx))
        .and_then(|buffer| document_uri(buffer.read(cx), cx));
    let handle = cx.entity().downgrade();
    workspace.toggle_modal(window, cx, |window, cx| {
        StructuralSearchReplaceModal::new(handle, client, current_file, window, cx)
    });
}

pub fn scope_label(scope: SsrScope) -> &'static str {
    match scope {
        SsrScope::Workspace => "Workspace",
        SsrScope::CurrentFile => "Current File",
    }
}

/// The `file:line` label of a match.
pub fn match_location(path: &str, line_number: u32) -> String {
    format!("{path}:{line_number}")
}

pub fn replaced_summary(count: u32) -> String {
    match count {
        1 => "Replaced 1 occurrence".to_string(),
        count => format!("Replaced {count} occurrences"),
    }
}

/// The predefined templates offered by the server and the one picked last.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TemplateCatalog {
    templates: Vec<SsrTemplate>,
    selected: Option<usize>,
}

impl TemplateCatalog {
    pub fn new(templates: Vec<SsrTemplate>) -> Self {
        Self {
            templates,
            selected: None,
        }
    }

    pub fn templates(&self) -> &[SsrTemplate] {
        &self.templates
    }

    pub fn is_empty(&self) -> bool {
        self.templates.is_empty()
    }

    pub fn selected(&self) -> Option<&SsrTemplate> {
        self.selected.map(|ix| &self.templates[ix])
    }

    /// Picks the template with `id`, returning the search and replace patterns it fills in.
    pub fn select(&mut self, id: &str) -> Option<(String, String)> {
        let ix = self
            .templates
            .iter()
            .position(|template| template.id == id)?;
        self.selected = Some(ix);
        let template = &self.templates[ix];
        Some((
            template.search_pattern.clone(),
            template.replace_pattern.clone().unwrap_or_default(),
        ))
    }

    pub fn label(&self) -> SharedString {
        match self.selected() {
            Some(template) => template.name.clone().into(),
            None if self.templates.is_empty() => "No templates".into(),
            None => "Choose a template".into(),
        }
    }
}

/// A validated search request, kept so that the results can be refreshed and replaced later.
#[derive(Clone, Debug, PartialEq)]
pub struct SearchQuery {
    pub search_pattern: String,
    pub scope: SsrScope,
    pub text_document: Option<TextDocumentIdentifier>,
}

impl SearchQuery {
    pub fn new(
        search_pattern: &str,
        scope: SsrScope,
        current_file: Option<&Uri>,
    ) -> Result<Self, String> {
        if search_pattern.trim().is_empty() {
            return Err("Enter a search pattern".to_string());
        }
        let text_document = match scope {
            SsrScope::Workspace => None,
            SsrScope::CurrentFile => Some(TextDocumentIdentifier::new(
                current_file
                    .cloned()
                    .ok_or_else(|| "No file is open in the editor".to_string())?,
            )),
        };
        Ok(Self {
            search_pattern: search_pattern.to_string(),
            scope,
            text_document,
        })
    }

    pub fn params(&self) -> SsrSearchParams {
        SsrSearchParams {
            search_pattern: self.search_pattern.clone(),
            scope: self.scope,
            text_document: self.text_document.clone(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReplaceMode {
    Selected,
    All,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MatchEntry {
    pub location: SharedString,
    pub ssr_match: SsrMatch,
    pub selected: bool,
}

/// The matches of a search, each of which can be excluded from replacement.
#[derive(Clone, Debug, PartialEq)]
pub struct SearchResults {
    query: SearchQuery,
    entries: Vec<MatchEntry>,
}

impl SearchResults {
    /// Every match starts out selected.
    pub fn new(
        query: SearchQuery,
        matches: Vec<SsrMatch>,
        mut path_label: impl FnMut(&Uri) -> String,
    ) -> Self {
        let entries = matches
            .into_iter()
            .map(|ssr_match| MatchEntry {
                location: match_location(&path_label(&ssr_match.uri), ssr_match.line_number).into(),
                ssr_match,
                selected: true,
            })
            .collect();
        Self { query, entries }
    }

    pub fn query(&self) -> &SearchQuery {
        &self.query
    }

    pub fn entries(&self) -> &[MatchEntry] {
        &self.entries
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn set_selected(&mut self, ix: usize, selected: bool) -> bool {
        match self.entries.get_mut(ix) {
            Some(entry) if entry.selected != selected => {
                entry.selected = selected;
                true
            }
            _ => false,
        }
    }

    pub fn set_all_selected(&mut self, selected: bool) {
        for entry in &mut self.entries {
            entry.selected = selected;
        }
    }

    pub fn selection_state(&self) -> ToggleState {
        let selected = self.entries.iter().filter(|entry| entry.selected).count();
        if selected == 0 {
            ToggleState::Unselected
        } else if selected == self.entries.len() {
            ToggleState::Selected
        } else {
            ToggleState::Indeterminate
        }
    }

    pub fn match_ids(&self, mode: ReplaceMode) -> Vec<String> {
        self.entries
            .iter()
            .filter(|entry| mode == ReplaceMode::All || entry.selected)
            .map(|entry| entry.ssr_match.id.clone())
            .collect()
    }

    /// The replace request for the matches chosen by `mode`, or `None` when there is nothing to
    /// replace. The pattern the matches were found with is used even if the editor changed since.
    pub fn replace_params(
        &self,
        replace_pattern: &str,
        mode: ReplaceMode,
    ) -> Option<SsrReplaceParams> {
        if replace_pattern.trim().is_empty() {
            return None;
        }
        let match_ids = self.match_ids(mode);
        if match_ids.is_empty() {
            return None;
        }
        Some(SsrReplaceParams {
            search_pattern: self.query.search_pattern.clone(),
            replace_pattern: replace_pattern.to_string(),
            match_ids,
        })
    }
}

/// How a match file is shown: relative to its worktree when it belongs to one.
fn display_path(project: &Project, uri: &Uri, cx: &App) -> String {
    let Ok(abs_path) = uri.to_file_path() else {
        return uri.as_str().to_string();
    };
    match project.find_worktree(&abs_path, cx) {
        Some((worktree, rel_path)) if rel_path.is_empty() => {
            worktree.read(cx).root_name_str().to_string()
        }
        Some((_, rel_path)) => rel_path.display(project.path_style(cx)).into_owned(),
        None => abs_path.display().to_string(),
    }
}

fn pattern_editor(
    placeholder: &str,
    languages: &Arc<LanguageRegistry>,
    window: &mut Window,
    cx: &mut Context<StructuralSearchReplaceModal>,
) -> Entity<Editor> {
    let editor = cx.new(|cx| {
        let mut editor = Editor::auto_height(PATTERN_MIN_LINES, PATTERN_MAX_LINES, window, cx);
        editor.set_placeholder_text(placeholder, window, cx);
        editor
    });
    if let Some(buffer) = editor.read(cx).buffer().read(cx).as_singleton() {
        let language = languages.language_for_name(RUST_LANGUAGE_NAME);
        cx.spawn(async move |_, cx| {
            if let Some(language) = language.await.log_err() {
                buffer.update(cx, |buffer, cx| buffer.set_language(Some(language), cx));
            }
        })
        .detach();
    }
    editor
}

pub struct StructuralSearchReplaceModal {
    workspace: WeakEntity<Workspace>,
    client: RoverClient,
    current_file: Option<Uri>,
    templates: TemplateCatalog,
    search_editor: Entity<Editor>,
    replace_editor: Entity<Editor>,
    scope: SsrScope,
    results: Option<SearchResults>,
    error: Option<SharedString>,
    active_match: Option<usize>,
    scroll_handle: UniformListScrollHandle,
    templates_task: Option<Task<()>>,
    search_task: Option<Task<()>>,
    replace_task: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl StructuralSearchReplaceModal {
    fn new(
        workspace: WeakEntity<Workspace>,
        client: RoverClient,
        current_file: Option<Uri>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let languages = client.project().read(cx).languages().clone();
        let search_editor =
            pattern_editor("Search pattern, e.g. $a.unwrap()", &languages, window, cx);
        let replace_editor = pattern_editor(
            "Replace pattern (optional), e.g. $a?",
            &languages,
            window,
            cx,
        );

        let modal = cx.weak_entity();
        let subscriptions = vec![cx.intercept_keystrokes(move |event, window, cx| {
            let Some(modal) = modal.upgrade() else {
                return;
            };
            let handled = modal.update(cx, |modal, cx| {
                modal.intercept_keystroke(&event.keystroke, window, cx)
            });
            if handled {
                cx.stop_propagation();
            }
        })];

        let templates_request = client.request::<SsrPredefined>(EmptyParams {}, cx);
        let templates_task = cx.spawn(async move |this, cx| {
            let templates = templates_request.await.log_err();
            this.update(cx, |this, cx| {
                this.templates_task = None;
                if let Some(result) = templates {
                    this.templates = TemplateCatalog::new(result.templates);
                }
                cx.notify();
            })
            .ok();
        });

        Self {
            workspace,
            client,
            current_file,
            templates: TemplateCatalog::default(),
            search_editor,
            replace_editor,
            scope: SsrScope::Workspace,
            results: None,
            error: None,
            active_match: None,
            scroll_handle: UniformListScrollHandle::new(),
            templates_task: Some(templates_task),
            search_task: None,
            replace_task: None,
            _subscriptions: subscriptions,
        }
    }

    pub fn results(&self) -> Option<&SearchResults> {
        self.results.as_ref()
    }

    fn intercept_keystroke(
        &mut self,
        keystroke: &gpui::Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let modifiers = &keystroke.modifiers;
        let is_search_shortcut = keystroke.key == "enter"
            && (modifiers.control || modifiers.platform)
            && !modifiers.shift
            && !modifiers.alt;
        let editor_focused = self.search_editor.focus_handle(cx).is_focused(window)
            || self.replace_editor.focus_handle(cx).is_focused(window);
        if !is_search_shortcut || !editor_focused {
            return false;
        }
        self.search(window, cx);
        true
    }

    fn select_template(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some((search, replace)) = self.templates.select(id) else {
            return;
        };
        self.search_editor
            .update(cx, |editor, cx| editor.set_text(search, window, cx));
        self.replace_editor
            .update(cx, |editor, cx| editor.set_text(replace, window, cx));
        window.focus(&self.search_editor.focus_handle(cx), cx);
        cx.notify();
    }

    fn set_scope(&mut self, scope: SsrScope, cx: &mut Context<Self>) {
        if self.scope != scope {
            self.scope = scope;
            cx.notify();
        }
    }

    fn replace_pattern(&self, cx: &App) -> String {
        self.replace_editor.read(cx).text(cx)
    }

    fn is_busy(&self) -> bool {
        self.search_task.is_some() || self.replace_task.is_some()
    }

    fn can_replace(&self, mode: ReplaceMode, cx: &App) -> bool {
        !self.is_busy()
            && self.results.as_ref().is_some_and(|results| {
                results
                    .replace_params(&self.replace_pattern(cx), mode)
                    .is_some()
            })
    }

    fn search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_busy() {
            return;
        }
        let pattern = self.search_editor.read(cx).text(cx);
        match SearchQuery::new(&pattern, self.scope, self.current_file.as_ref()) {
            Ok(query) => self.run_search(query, window, cx),
            Err(error) => {
                self.error = Some(error.into());
                cx.notify();
            }
        }
    }

    fn run_search(&mut self, query: SearchQuery, window: &mut Window, cx: &mut Context<Self>) {
        let request = self.client.request::<SsrSearch>(query.params(), cx);
        self.search_task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = request.await;
            this.update(cx, |this, cx| {
                this.search_task = None;
                this.active_match = None;
                match result {
                    Ok(result) => match result.parse_error {
                        Some(parse_error) => {
                            this.results = None;
                            this.error = Some(parse_error.into());
                        }
                        None => {
                            let project = this.client.project().read(cx);
                            this.results = Some(SearchResults::new(query, result.matches, |uri| {
                                display_path(project, uri, cx)
                            }));
                            this.error = None;
                        }
                    },
                    Err(error) => {
                        this.results = None;
                        this.error = Some(format!("{error:#}").into());
                    }
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn replace(&mut self, mode: ReplaceMode, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_busy() {
            return;
        }
        let Some(results) = &self.results else {
            return;
        };
        let Some(params) = results.replace_params(&self.replace_pattern(cx), mode) else {
            return;
        };
        let query = results.query().clone();
        let request = self.client.request::<SsrReplace>(params, cx);
        self.replace_task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = request.await;
            this.update_in(cx, |this, window, cx| {
                this.replace_task = None;
                match result {
                    Ok(result) => match result.parse_error {
                        Some(parse_error) => this.error = Some(parse_error.into()),
                        None => {
                            this.show_toast(replaced_summary(result.replaced_count), cx);
                            match mode {
                                ReplaceMode::All => cx.emit(DismissEvent),
                                ReplaceMode::Selected => this.run_search(query, window, cx),
                            }
                        }
                    },
                    Err(error) => this.error = Some(format!("{error:#}").into()),
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn show_toast(&self, message: String, cx: &mut App) {
        self.workspace
            .update(cx, |workspace, cx| {
                workspace.show_toast(
                    Toast::new(NotificationId::unique::<Self>(), message).autohide(),
                    cx,
                );
            })
            .ok();
    }

    fn toggle_match(&mut self, ix: usize, selected: bool, cx: &mut Context<Self>) {
        if let Some(results) = &mut self.results
            && results.set_selected(ix, selected)
        {
            cx.notify();
        }
    }

    fn toggle_all_matches(&mut self, selected: bool, cx: &mut Context<Self>) {
        if let Some(results) = &mut self.results {
            results.set_all_selected(selected);
            cx.notify();
        }
    }

    /// Opens the match in the active pane and selects it, keeping the modal focused.
    fn open_match(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = self
            .results
            .as_ref()
            .and_then(|results| results.entries().get(ix))
        else {
            return;
        };
        let Ok(path) = entry.ssr_match.uri.to_file_path() else {
            return;
        };
        let range = entry.ssr_match.range;
        self.active_match = Some(ix);
        cx.notify();
        let Some(open) = self
            .workspace
            .update(cx, |workspace, cx| {
                workspace.open_abs_path(
                    path,
                    OpenOptions {
                        focus: Some(false),
                        ..OpenOptions::default()
                    },
                    window,
                    cx,
                )
            })
            .log_err()
        else {
            return;
        };
        cx.spawn_in(window, async move |_, cx| {
            let item = open.await?;
            if let Some(editor) = item.downcast::<Editor>() {
                editor.update_in(cx, |editor, window, cx| {
                    if let Some(buffer) = editor.buffer().read(cx).as_singleton() {
                        select_lsp_ranges(editor, &buffer, &[range], window, cx);
                    }
                })?;
            }
            anyhow::Ok(())
        })
        .detach_and_log_err(cx);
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

    fn render_templates(&self, window: &mut Window, cx: &mut Context<Self>) -> DropdownMenu {
        let this = cx.entity().downgrade();
        let templates = self.templates.templates().to_vec();
        let selected = self
            .templates
            .selected()
            .map(|template| template.id.clone());
        let menu = ContextMenu::build(window, cx, move |mut menu, _, _| {
            for template in templates {
                let this = this.clone();
                let is_selected = selected.as_ref() == Some(&template.id);
                let id = template.id;
                menu = menu.toggleable_entry(
                    template.name,
                    is_selected,
                    IconPosition::Start,
                    None,
                    move |window, cx| {
                        this.update(cx, |this, cx| this.select_template(&id, window, cx))
                            .ok();
                    },
                );
            }
            menu
        });
        let label = if self.templates_task.is_some() {
            "Loading templates…".into()
        } else {
            self.templates.label()
        };
        DropdownMenu::new("ssr-templates", label, menu)
            .style(DropdownStyle::Outlined)
            .full_width(true)
            .disabled(self.templates.is_empty())
    }

    fn render_scope(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let scopes = [SsrScope::Workspace, SsrScope::CurrentFile];
        let buttons = scopes.map(|scope| {
            let this = cx.entity().downgrade();
            ToggleButtonSimple::new(scope_label(scope), move |_, _, cx| {
                this.update(cx, |this, cx| this.set_scope(scope, cx)).ok();
            })
        });
        let selected_index = scopes
            .iter()
            .position(|scope| *scope == self.scope)
            .unwrap_or_default();
        ToggleButtonGroup::single_row("ssr-scope", buttons)
            .style(ToggleButtonGroupStyle::Outlined)
            .selected_index(selected_index)
            .auto_width()
    }

    fn render_match(&self, ix: usize, entry: &MatchEntry, cx: &mut Context<Self>) -> AnyElement {
        let state = if entry.selected {
            ToggleState::Selected
        } else {
            ToggleState::Unselected
        };
        h_flex()
            .w_full()
            .gap_1()
            .child(
                Checkbox::new(("ssr-match-selected", ix), state).on_click(cx.listener(
                    move |this, state: &ToggleState, _, cx| {
                        this.toggle_match(ix, state.selected(), cx)
                    },
                )),
            )
            .child(
                ListItem::new(("ssr-match", ix))
                    .spacing(ListItemSpacing::Dense)
                    .toggle_state(self.active_match == Some(ix))
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.open_match(ix, window, cx)),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .min_w_0()
                            .child(
                                Label::new(entry.location.clone())
                                    .size(LabelSize::Small)
                                    .color(Color::Muted),
                            )
                            .child(
                                Label::new(entry.ssr_match.preview_line.trim().to_string())
                                    .size(LabelSize::Small)
                                    .buffer_font(cx)
                                    .truncate(),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_results(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if let Some(error) = &self.error {
            return Some(
                h_flex()
                    .gap_1()
                    .child(
                        Icon::new(IconName::XCircle)
                            .size(IconSize::Small)
                            .color(Color::Error),
                    )
                    .child(
                        Label::new(error.clone())
                            .size(LabelSize::Small)
                            .color(Color::Error),
                    )
                    .into_any_element(),
            );
        }
        let results = self.results.as_ref()?;
        if results.is_empty() {
            return Some(
                Label::new("No matches found")
                    .size(LabelSize::Small)
                    .color(Color::Muted)
                    .into_any_element(),
            );
        }
        let count = results.entries().len();
        let summary = match count {
            1 => "1 match".to_string(),
            count => format!("{count} matches"),
        };
        Some(
            v_flex()
                .gap_1()
                .child(
                    Checkbox::new("ssr-select-all", results.selection_state())
                        .label(summary)
                        .label_size(LabelSize::Small)
                        .on_click(cx.listener(|this, state: &ToggleState, _, cx| {
                            this.toggle_all_matches(state.selected(), cx)
                        })),
                )
                .child(
                    div()
                        .h(rems(16.))
                        .w_full()
                        .child(
                            uniform_list(
                                "ssr-matches",
                                count,
                                cx.processor(|this, range: Range<usize>, _, cx| {
                                    let entries = this
                                        .results
                                        .as_ref()
                                        .map(|results| results.entries()[range.clone()].to_vec())
                                        .unwrap_or_default();
                                    range
                                        .zip(entries)
                                        .map(|(ix, entry)| this.render_match(ix, &entry, cx))
                                        .collect()
                                }),
                            )
                            .size_full()
                            .track_scroll(&self.scroll_handle),
                        )
                        .vertical_scrollbar_for(&self.scroll_handle, window, cx),
                )
                .into_any_element(),
        )
    }

    fn render_footer(&self, cx: &mut Context<Self>) -> ModalFooter {
        let searching = self.search_task.is_some();
        let replacing = self.replace_task.is_some();
        let buttons = h_flex()
            .gap_1()
            .child(
                Button::new("ssr-search", "Search")
                    .style(ButtonStyle::Filled)
                    .loading(searching)
                    .disabled(self.is_busy())
                    .on_click(cx.listener(|this, _, window, cx| this.search(window, cx))),
            )
            .child(
                Button::new("ssr-replace-selected", "Replace Selected")
                    .loading(replacing)
                    .disabled(!self.can_replace(ReplaceMode::Selected, cx))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.replace(ReplaceMode::Selected, window, cx)
                    })),
            )
            .child(
                Button::new("ssr-replace-all", "Replace All")
                    .disabled(!self.can_replace(ReplaceMode::All, cx))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.replace(ReplaceMode::All, window, cx)
                    })),
            );
        ModalFooter::new()
            .start_slot(Button::new("ssr-cancel", "Close").on_click(
                cx.listener(|this, _, window, cx| this.cancel(&menu::Cancel, window, cx)),
            ))
            .end_slot(buttons)
    }
}

impl EventEmitter<DismissEvent> for StructuralSearchReplaceModal {}
impl ModalView for StructuralSearchReplaceModal {}

impl Focusable for StructuralSearchReplaceModal {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.search_editor.focus_handle(cx)
    }
}

impl Render for StructuralSearchReplaceModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let results = self.render_results(window, cx);
        let current_file_hint = (self.scope == SsrScope::CurrentFile)
            .then(|| self.current_file.as_ref())
            .flatten()
            .and_then(|uri| uri.to_file_path().ok())
            .and_then(|path| {
                path.file_name()
                    .map(|name| name.to_string_lossy().into_owned())
            });

        v_flex()
            .key_context("StructuralSearchReplaceModal")
            .on_action(cx.listener(Self::cancel))
            .on_action(cx.listener(Self::cancel_editor))
            .elevation_3(cx)
            .w(rems(44.))
            .child(
                Modal::new("structural-search-replace", None)
                    .header(ModalHeader::new().headline("Structural Search and Replace"))
                    .section(
                        Section::new().child(
                            v_flex()
                                .gap_3()
                                .child(render_field(
                                    "Predefined templates",
                                    self.render_templates(window, cx),
                                ))
                                .child(render_field(
                                    "Search pattern",
                                    render_input(&self.search_editor, cx),
                                ))
                                .child(render_field(
                                    "Replace pattern",
                                    render_input(&self.replace_editor, cx),
                                ))
                                .child(render_field(
                                    "Scope",
                                    h_flex().gap_2().child(self.render_scope(cx)).when_some(
                                        current_file_hint,
                                        |this, name| {
                                            this.child(
                                                Label::new(name)
                                                    .size(LabelSize::Small)
                                                    .color(Color::Muted),
                                            )
                                        },
                                    ),
                                ))
                                .children(results),
                        ),
                    )
                    .footer(self.render_footer(cx)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{SsrPredefinedResult, SsrReplaceResult, SsrSearchResult};
    use serde_json::json;

    fn uri(path: &str) -> Uri {
        path.parse().unwrap()
    }

    fn templates() -> TemplateCatalog {
        let result: SsrPredefinedResult = serde_json::from_value(json!({
            "templates": [
                {
                    "id": "constants = 1",
                    "name": "Constants equal to 1",
                    "searchPattern": "const 'Name: '_t = 1;",
                },
                {
                    "id": "unwrap",
                    "name": "Unwrap to question mark",
                    "searchPattern": "$a.unwrap()",
                    "replacePattern": "$a?",
                },
            ]
        }))
        .unwrap();
        TemplateCatalog::new(result.templates)
    }

    fn search_result() -> SsrSearchResult {
        serde_json::from_value(json!({
            "matches": [
                {
                    "id": "m1",
                    "uri": "file:///project/src/main.rs",
                    "range": { "start": { "line": 3, "character": 4 }, "end": { "line": 3, "character": 14 } },
                    "previewLine": "    x.unwrap();",
                    "lineNumber": 4,
                },
                {
                    "id": "m2",
                    "uri": "file:///project/src/lib.rs",
                    "range": { "start": { "line": 9, "character": 0 }, "end": { "line": 9, "character": 10 } },
                    "previewLine": "y.unwrap()",
                    "lineNumber": 10,
                },
                {
                    "id": "m3",
                    "uri": "file:///project/src/lib.rs",
                    "range": { "start": { "line": 19, "character": 2 }, "end": { "line": 19, "character": 9 } },
                    "previewLine": "z.unwrap()",
                    "lineNumber": 20,
                },
            ]
        }))
        .unwrap()
    }

    fn results() -> SearchResults {
        let query = SearchQuery::new("$a.unwrap()", SsrScope::Workspace, None).unwrap();
        SearchResults::new(query, search_result().matches, |uri| {
            uri.as_str()
                .trim_start_matches("file:///project/")
                .to_string()
        })
    }

    #[test]
    fn ssr_modal_loads_templates() {
        let mut catalog = templates();
        assert_eq!(catalog.templates().len(), 2);
        assert_eq!(catalog.label(), "Choose a template");
        assert!(catalog.selected().is_none());

        assert_eq!(
            catalog.select("unwrap"),
            Some(("$a.unwrap()".to_string(), "$a?".to_string()))
        );
        assert_eq!(catalog.label(), "Unwrap to question mark");

        assert_eq!(
            catalog.select("constants = 1"),
            Some(("const 'Name: '_t = 1;".to_string(), String::new()))
        );
        assert_eq!(catalog.label(), "Constants equal to 1");

        assert_eq!(catalog.select("missing"), None);
        assert_eq!(catalog.selected().unwrap().id, "constants = 1");

        let empty: SsrPredefinedResult = serde_json::from_value(json!({})).unwrap();
        let empty = TemplateCatalog::new(empty.templates);
        assert!(empty.is_empty());
        assert_eq!(empty.label(), "No templates");
    }

    #[test]
    fn ssr_modal_builds_search_params() {
        let file = uri("file:///project/src/main.rs");
        let workspace = SearchQuery::new("$a.unwrap()", SsrScope::Workspace, Some(&file)).unwrap();
        assert_eq!(
            serde_json::to_value(workspace.params()).unwrap(),
            json!({ "searchPattern": "$a.unwrap()", "scope": "workspace" })
        );

        let current = SearchQuery::new("foo($x)\n", SsrScope::CurrentFile, Some(&file)).unwrap();
        assert_eq!(
            serde_json::to_value(current.params()).unwrap(),
            json!({
                "searchPattern": "foo($x)\n",
                "scope": "currentFile",
                "textDocument": { "uri": "file:///project/src/main.rs" },
            })
        );

        assert!(SearchQuery::new(" \n", SsrScope::Workspace, Some(&file)).is_err());
        assert!(SearchQuery::new("$a", SsrScope::CurrentFile, None).is_err());
    }

    #[test]
    fn ssr_modal_lists_matches() {
        let results = results();
        let locations: Vec<_> = results
            .entries()
            .iter()
            .map(|entry| entry.location.as_ref())
            .collect();
        assert_eq!(
            locations,
            ["src/main.rs:4", "src/lib.rs:10", "src/lib.rs:20"]
        );
        assert_eq!(results.selection_state(), ToggleState::Selected);
        assert_eq!(scope_label(SsrScope::CurrentFile), "Current File");
    }

    #[test]
    fn ssr_modal_filters_selected_matches() {
        let mut results = results();
        assert!(results.set_selected(1, false));
        assert!(!results.set_selected(1, false));
        assert!(!results.set_selected(7, false));
        assert_eq!(results.selection_state(), ToggleState::Indeterminate);
        assert_eq!(results.match_ids(ReplaceMode::Selected), ["m1", "m3"]);
        assert_eq!(results.match_ids(ReplaceMode::All), ["m1", "m2", "m3"]);

        results.set_all_selected(false);
        assert_eq!(results.selection_state(), ToggleState::Unselected);
        assert!(results.match_ids(ReplaceMode::Selected).is_empty());
        assert!(
            results
                .replace_params("$a?", ReplaceMode::Selected)
                .is_none()
        );
        assert!(results.replace_params("$a?", ReplaceMode::All).is_some());

        results.set_all_selected(true);
        assert_eq!(results.selection_state(), ToggleState::Selected);
    }

    #[test]
    fn ssr_modal_builds_replace_params() {
        let mut results = results();
        results.set_selected(0, false);
        assert_eq!(
            serde_json::to_value(results.replace_params("$a?", ReplaceMode::Selected)).unwrap(),
            json!({
                "searchPattern": "$a.unwrap()",
                "replacePattern": "$a?",
                "matchIds": ["m2", "m3"],
            })
        );
        assert_eq!(
            results
                .replace_params("$a?", ReplaceMode::All)
                .unwrap()
                .match_ids,
            ["m1", "m2", "m3"]
        );
        assert!(results.replace_params("  ", ReplaceMode::All).is_none());

        let empty = SearchResults::new(results.query().clone(), Vec::new(), |_| String::new());
        assert!(empty.is_empty());
        assert!(empty.replace_params("$a?", ReplaceMode::All).is_none());
    }

    #[test]
    fn ssr_modal_reports_replacements() {
        let result: SsrReplaceResult =
            serde_json::from_value(json!({ "replacedCount": 3 })).unwrap();
        assert_eq!(
            replaced_summary(result.replaced_count),
            "Replaced 3 occurrences"
        );
        assert_eq!(replaced_summary(1), "Replaced 1 occurrence");
        assert_eq!(replaced_summary(0), "Replaced 0 occurrences");
        assert_eq!(match_location("src/lib.rs", 12), "src/lib.rs:12");
    }
}
