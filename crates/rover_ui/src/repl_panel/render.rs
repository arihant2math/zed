//! Rendering of the console panel: toolbar, banners, input and variables tree.

use std::ops::Range;

use gpui::{Action, Entity, KeyContext, uniform_list};
use ui::{Banner, ContextMenu, ListItem, PopoverMenu, Tooltip, WithScrollbar, prelude::*};

use super::{
    EVCXR_CRATE, PROMPT, REPL_PANEL_KEY, RustReplPanel, SessionStatus, VariableEntry,
    state::variable_icon,
};
use crate::actions::{
    ClearRustRepl, ExecuteRustRepl, RestartRustRepl, StopRustRepl, ToggleRustReplVariables,
};

const NO_VARIABLES_TEXT: &str = "No variables yet";
const EVCXR_MIN_VERSION: &str = "0.14.2";

impl RustReplPanel {
    fn render_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let focus_handle = self.focus_handle.clone();
        let running = self.state.is_running();
        let executing = self.state.is_executing();
        let button =
            |id: &'static str, icon: IconName, title: &'static str, action: &dyn Action| {
                IconButton::new(id, icon)
                    .icon_size(IconSize::Small)
                    .tooltip(Tooltip::for_action_title_in(title, action, &focus_handle))
            };
        let toggle = |id: &'static str, icon: IconName, title: &'static str, selected: bool| {
            IconButton::new(id, icon)
                .icon_size(IconSize::Small)
                .toggle_state(selected)
                .tooltip(Tooltip::text(title))
        };
        let status = match self.state.status() {
            SessionStatus::NotStarted => "Not started",
            SessionStatus::Starting => "Starting…",
            SessionStatus::Running if executing => "Executing…",
            SessionStatus::Running => "Running",
            SessionStatus::Stopped => "Stopped",
            SessionStatus::EvcxrMissing => "evcxr is not installed",
            SessionStatus::Failed(_) => "Error",
        };
        let this = cx.weak_entity();

        h_flex()
            .px_1()
            .py_0p5()
            .gap_0p5()
            .border_b_1()
            .border_color(cx.theme().colors().border)
            .child(
                button(
                    "repl-execute",
                    IconName::PlayFilled,
                    "Execute (Ctrl+Enter)",
                    &ExecuteRustRepl,
                )
                .disabled(!running || executing)
                .on_click(
                    cx.listener(|this, _, window, cx| this.execute(&ExecuteRustRepl, window, cx)),
                ),
            )
            .child(
                button(
                    "repl-restart",
                    IconName::RotateCw,
                    "Restart Console",
                    &RestartRustRepl,
                )
                .on_click(
                    cx.listener(|this, _, window, cx| this.restart(&RestartRustRepl, window, cx)),
                ),
            )
            .child(
                button("repl-stop", IconName::Stop, "Stop Console", &StopRustRepl)
                    .disabled(!running)
                    .on_click(
                        cx.listener(|this, _, window, cx| this.stop(&StopRustRepl, window, cx)),
                    ),
            )
            .child(
                button("repl-clear", IconName::Eraser, "Clear", &ClearRustRepl).on_click(
                    cx.listener(|this, _, window, cx| this.clear(&ClearRustRepl, window, cx)),
                ),
            )
            .child(div().w_px().h_4().mx_1().bg(cx.theme().colors().border))
            .child(
                toggle(
                    "repl-soft-wrap",
                    IconName::TextWrap,
                    "Soft-Wrap",
                    self.soft_wrap,
                )
                .on_click(cx.listener(|this, _, _, cx| this.toggle_soft_wrap(cx))),
            )
            .child(
                toggle(
                    "repl-scroll-to-end",
                    IconName::ArrowDown,
                    "Scroll to the End",
                    self.scroll_to_end,
                )
                .on_click(cx.listener(|this, _, window, cx| this.toggle_scroll_to_end(window, cx))),
            )
            .child(
                PopoverMenu::new("repl-history")
                    .menu(move |window, cx| {
                        this.update(cx, |this, cx| this.build_history_menu(window, cx))
                            .ok()
                    })
                    .anchor(gpui::Anchor::TopLeft)
                    .with_handle(self.history_menu_handle.clone())
                    .trigger_with_tooltip(
                        IconButton::new("repl-history-button", IconName::HistoryRerun)
                            .icon_size(IconSize::Small),
                        Tooltip::text("Browse History"),
                    ),
            )
            .child(
                IconButton::new("repl-variables", IconName::Eye)
                    .icon_size(IconSize::Small)
                    .toggle_state(self.state.show_variables())
                    .tooltip(Tooltip::for_action_title_in(
                        "Show Variables",
                        &ToggleRustReplVariables,
                        &self.focus_handle,
                    ))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle_variables(&ToggleRustReplVariables, window, cx)
                    })),
            )
            .child(div().flex_1())
            .child(
                Label::new(status)
                    .size(LabelSize::Small)
                    .color(Color::Muted),
            )
    }

    fn build_history_menu(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<ContextMenu> {
        let entries: Vec<String> = self
            .state
            .history()
            .entries()
            .iter()
            .rev()
            .cloned()
            .collect();
        let panel = cx.weak_entity();
        ContextMenu::build(window, cx, move |mut menu, _, _| {
            if entries.is_empty() {
                return menu.label("No history");
            }
            for entry in entries {
                let mut lines = entry.lines();
                let first = lines.next().unwrap_or_default();
                let label = if lines.next().is_some() {
                    format!("{first} …")
                } else {
                    first.to_string()
                };
                let panel = panel.clone();
                menu = menu.entry(label, None, move |window, cx| {
                    panel
                        .update(cx, |panel, cx| {
                            panel.insert_history_entry(&entry, window, cx)
                        })
                        .ok();
                });
            }
            menu
        })
    }

    fn render_banner(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        match self.state.status() {
            SessionStatus::EvcxrMissing => Some(
                Banner::new()
                    .severity(Severity::Error)
                    .child(
                        v_flex()
                            .child(Label::new(format!("{EVCXR_CRATE} is not installed")))
                            .child(
                                Label::new(format!(
                                    "Need at least {EVCXR_CRATE} {EVCXR_MIN_VERSION}"
                                ))
                                .size(LabelSize::Small)
                                .color(Color::Muted),
                            ),
                    )
                    .action_slot(
                        Button::new("repl-install-evcxr", format!("Install {EVCXR_CRATE}"))
                            .label_size(LabelSize::Small)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.install_evcxr(window, cx)),
                            ),
                    )
                    .into_any_element(),
            ),
            SessionStatus::Failed(error) => Some(
                Banner::new()
                    .severity(Severity::Error)
                    .child(v_flex().child(Label::new("Can't start evcxr.")).children(
                        error.lines().map(|line| {
                            Label::new(line.to_string())
                                .size(LabelSize::Small)
                                .color(Color::Muted)
                        }),
                    ))
                    .action_slot(
                        Button::new("repl-retry", "Restart")
                            .label_size(LabelSize::Small)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.restart(&RestartRustRepl, window, cx)
                            })),
                    )
                    .into_any_element(),
            ),
            SessionStatus::NotStarted | SessionStatus::Stopped => Some(
                h_flex()
                    .px_2()
                    .py_1()
                    .gap_2()
                    .child(
                        Label::new(if self.state.status() == &SessionStatus::Stopped {
                            "The console is stopped."
                        } else {
                            "The console is not running."
                        })
                        .size(LabelSize::Small)
                        .color(Color::Muted),
                    )
                    .child(
                        Button::new("repl-start", "Start Console")
                            .label_size(LabelSize::Small)
                            .on_click(cx.listener(|this, _, window, cx| this.start(window, cx))),
                    )
                    .into_any_element(),
            ),
            SessionStatus::Starting | SessionStatus::Running => None,
        }
    }

    fn render_input(&self, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .h(rems(6.))
            .flex_none()
            .items_start()
            .px_2()
            .pt_1()
            .gap_1()
            .border_t_1()
            .border_color(cx.theme().colors().border)
            .child(
                Label::new(PROMPT.trim_end())
                    .buffer_font(cx)
                    .color(Color::Accent),
            )
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .min_w_0()
                    .child(self.input_editor.clone()),
            )
    }

    fn render_variable(
        &self,
        ix: usize,
        entry: &VariableEntry,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let path = entry.path.clone();
        ListItem::new(("repl-variable", ix))
            .indent_level(entry.depth)
            .indent_step_size(px(12.))
            .spacing(ui::ListItemSpacing::Sparse)
            .toggle(entry.expandable.then_some(entry.expanded))
            .on_toggle(cx.listener(move |this, _, _, cx| {
                this.state.toggle_variable(&path);
                cx.notify();
            }))
            .start_slot(
                Icon::new(variable_icon(&entry.kind))
                    .size(IconSize::Small)
                    .color(Color::Muted),
            )
            .tooltip(Tooltip::text(entry.kind.clone()))
            .child(
                h_flex()
                    .gap_1()
                    .min_w_0()
                    .child(Label::new(entry.name.clone()).buffer_font(cx))
                    .children(entry.detail.clone().map(|detail| {
                        Label::new(detail)
                            .buffer_font(cx)
                            .color(Color::Muted)
                            .truncate()
                    })),
            )
            .into_any_element()
    }

    fn render_variables(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tree = self.state.variables();
        let content = if tree.is_empty() {
            v_flex()
                .flex_1()
                .p_4()
                .items_center()
                .child(Label::new(NO_VARIABLES_TEXT).color(Color::Muted))
                .into_any_element()
        } else {
            div()
                .flex_1()
                .min_h_0()
                .child(
                    uniform_list(
                        "repl-variables",
                        tree.entries().len(),
                        cx.processor(|this, range: Range<usize>, _, cx| {
                            let entries = this.state.variables().entries()[range.clone()].to_vec();
                            range
                                .zip(entries)
                                .map(|(ix, entry)| this.render_variable(ix, &entry, cx))
                                .collect()
                        }),
                    )
                    .size_full()
                    .track_scroll(&self.variables_scroll_handle),
                )
                .vertical_scrollbar_for(&self.variables_scroll_handle, window, cx)
                .into_any_element()
        };
        v_flex()
            .h_full()
            .w(relative(1. / 3.))
            .border_l_1()
            .border_color(cx.theme().colors().border)
            .child(
                h_flex()
                    .px_2()
                    .py_0p5()
                    .border_b_1()
                    .border_color(cx.theme().colors().border)
                    .child(Label::new("Variables").size(LabelSize::Small))
                    .child(div().flex_1())
                    .child(
                        IconButton::new("repl-hide-variables", IconName::Close)
                            .icon_size(IconSize::Small)
                            .tooltip(Tooltip::text("Hide Variables"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.toggle_variables(&ToggleRustReplVariables, window, cx)
                            })),
                    ),
            )
            .child(content)
    }
}

impl Render for RustReplPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut key_context = KeyContext::new_with_defaults(cx.platform_info().os);
        key_context.add(REPL_PANEL_KEY);

        let console = v_flex()
            .h_full()
            .flex_1()
            .min_w_0()
            .child(self.render_toolbar(cx))
            .children(self.render_banner(cx))
            .child(div().flex_1().min_h_0().child(self.output_editor.clone()))
            .child(self.render_input(cx));

        h_flex()
            .id("rust-repl-panel")
            .key_context(key_context)
            .track_focus(&self.focus_handle)
            .size_full()
            .bg(cx.theme().colors().panel_background)
            .on_action(cx.listener(Self::start_action))
            .on_action(cx.listener(Self::execute))
            .on_action(cx.listener(Self::restart))
            .on_action(cx.listener(Self::stop))
            .on_action(cx.listener(Self::clear))
            .on_action(cx.listener(Self::toggle_variables))
            .child(console)
            .when(self.state.show_variables(), |this| {
                this.child(self.render_variables(window, cx))
            })
    }
}
