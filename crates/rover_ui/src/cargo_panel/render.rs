//! Rendering and mouse handling of the Cargo panel rows, toolbar and context menu.

use gpui::{
    Action, ClickEvent, DismissEvent, Focusable, KeyContext, MouseDownEvent, Point, anchored,
    deferred, uniform_list,
};
use ui::{
    Checkbox, ContextMenu, Indicator, ToggleState, Tooltip, TreeViewItem, WithScrollbar, prelude::*,
};

use super::{
    CARGO_PANEL_KEY, CargoEntry, CargoNode, CargoPanel, NO_PROJECTS_TEXT, capitalize,
    launch_command, status_presentation, target_icon, target_tooltip,
};
use crate::{
    actions::{
        AttachCargoToml, CollapseAllCargoNodes, DetachCargoProject, DisableAllFeatures,
        EnableAllFeatures, ExpandAllCargoNodes, OpenCargoToml, OpenCrateRoot, RefreshCargoProjects,
        RunCargoTarget,
    },
    protocol::FeatureState,
};

impl CargoPanel {
    fn on_entry_click(
        &mut self,
        ix: usize,
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(entry) = self.tree.entries().get(ix).cloned() else {
            return;
        };
        self.selected = Some(entry.id.clone());
        if !event.is_keyboard() {
            window.focus(&self.focus_handle, cx);
        }
        if event.click_count() > 1 {
            self.activate_entry(&entry, window, cx);
        }
        cx.notify();
    }

    fn deploy_context_menu(
        &mut self,
        position: Point<Pixels>,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(entry) = self.tree.entries().get(ix).cloned() else {
            return;
        };
        self.selected = Some(entry.id.clone());
        let focus_handle = self.focus_handle.clone();
        let this = cx.entity().downgrade();
        let context_menu = match entry.node {
            CargoNode::Project { project } => {
                let manifest_path = self.tree.projects()[project].manifest_path.clone();
                ContextMenu::build(window, cx, move |menu, _, _| {
                    menu.context(focus_handle)
                        .entry("Refresh Project", None, move |_, cx| {
                            let manifest_path = manifest_path.clone();
                            this.update(cx, |this, cx| this.refresh(Some(manifest_path), cx))
                                .ok();
                        })
                        .action("Open Cargo.toml", OpenCargoToml.boxed_clone())
                        .separator()
                        .action("Detach Project", DetachCargoProject.boxed_clone())
                })
            }
            CargoNode::Target { .. } => {
                let run_label = self
                    .tree
                    .target(entry.node)
                    .and_then(|(_, _, target)| launch_command(target.kind))
                    .map(capitalize);
                ContextMenu::build(window, cx, move |menu, _, _| {
                    menu.context(focus_handle)
                        .when_some(run_label, |menu, label| {
                            menu.action(label, RunCargoTarget.boxed_clone())
                        })
                        .action("Open Crate Root", OpenCrateRoot.boxed_clone())
                })
            }
            CargoNode::Features { .. } => ContextMenu::build(window, cx, move |menu, _, _| {
                menu.context(focus_handle)
                    .action("Enable All Features", EnableAllFeatures.boxed_clone())
                    .action("Disable All Features", DisableAllFeatures.boxed_clone())
            }),
            CargoNode::WorkspaceMember { .. } => {
                ContextMenu::build(window, cx, move |menu, _, _| {
                    menu.context(focus_handle)
                        .action("Open Cargo.toml", OpenCargoToml.boxed_clone())
                })
            }
            CargoNode::Targets { .. } | CargoNode::Feature { .. } => {
                cx.notify();
                return;
            }
        };
        window.focus(&context_menu.focus_handle(cx), cx);
        let subscription = cx.subscribe(&context_menu, |this, _, _: &DismissEvent, cx| {
            this.context_menu.take();
            cx.notify();
        });
        self.context_menu = Some((context_menu, position, subscription));
        cx.notify();
    }

    fn render_entry(&self, ix: usize, entry: &CargoEntry, cx: &mut Context<Self>) -> AnyElement {
        let selected = self.selected.as_ref() == Some(&entry.id);
        let mut icon = IconName::Box;
        let mut tooltip = None;
        let mut indicator = None;
        let mut checkbox = None;
        let mut detail = None;
        match entry.node {
            CargoNode::Project { project } => {
                let (color, text) = status_presentation(&self.tree.projects()[project].status);
                indicator = Some(Indicator::dot().color(color));
                tooltip = Some(text);
            }
            CargoNode::WorkspaceMember { .. } => icon = IconName::BoxOpen,
            CargoNode::Targets { .. } => icon = IconName::ListTree,
            CargoNode::Target { .. } => {
                if let Some((_, _, target)) = self.tree.target(entry.node) {
                    icon = target_icon(target.kind);
                    tooltip = Some(target_tooltip(target).into());
                }
            }
            CargoNode::Features { .. } => icon = IconName::Settings,
            CargoNode::Feature { .. } => {
                icon = IconName::Hash;
                if let Some(feature) = self.tree.feature(entry.node) {
                    let state = match feature.state {
                        FeatureState::Enabled => ToggleState::Selected,
                        FeatureState::Disabled => ToggleState::Unselected,
                    };
                    let node = entry.node;
                    checkbox = Some(Checkbox::new(("cargo-feature", ix), state).on_click(
                        cx.listener(move |this, _, _, cx| this.toggle_feature(node, cx)),
                    ));
                    if !feature.deps.is_empty() {
                        detail = Some(feature.deps.join(", "));
                    }
                }
            }
        }

        let id = entry.id.clone();
        let item = TreeViewItem::new(("cargo-entry-item", ix), entry.name.clone())
            .root_item(entry.expandable)
            .expanded(entry.expanded)
            .toggle_state(selected)
            .on_toggle(cx.listener(move |this, _, _, cx| this.toggle_expanded(&id, cx)))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                this.on_entry_click(ix, event, window, cx)
            }))
            .on_secondary_mouse_down(cx.listener(
                move |this, event: &MouseDownEvent, window, cx| {
                    this.deploy_context_menu(event.position, ix, window, cx)
                },
            ))
            .when_some(tooltip, |item, tooltip| {
                item.tooltip(Tooltip::text(tooltip))
            });

        h_flex()
            .id(("cargo-entry", ix))
            .w_full()
            .pl(px(12. * entry.depth as f32))
            .pr_2()
            .gap_1()
            .child(Icon::new(icon).size(IconSize::Small).color(Color::Muted))
            .children(checkbox)
            .child(div().flex_1().min_w_0().overflow_hidden().child(item))
            .children(detail.map(|detail| {
                Label::new(detail)
                    .size(LabelSize::Small)
                    .color(Color::Muted)
                    .truncate()
            }))
            .children(indicator)
            .into_any_element()
    }

    fn render_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let has_projects = !self.tree.projects().is_empty();
        let has_selected_project = self.selected_project().is_some();
        let focus_handle = self.focus_handle.clone();
        let button =
            |id: &'static str, icon: IconName, title: &'static str, action: &dyn Action| {
                IconButton::new(id, icon)
                    .icon_size(IconSize::Small)
                    .tooltip(Tooltip::for_action_title_in(title, action, &focus_handle))
            };
        v_flex()
            .p_1()
            .gap_1()
            .border_b_1()
            .border_color(cx.theme().colors().border)
            .child(
                h_flex()
                    .gap_0p5()
                    .child(
                        button(
                            "cargo-refresh",
                            IconName::RotateCw,
                            "Refresh All Cargo Projects",
                            &RefreshCargoProjects,
                        )
                        .disabled(!has_projects)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.refresh_all(&RefreshCargoProjects, window, cx)
                        })),
                    )
                    .child(
                        button(
                            "cargo-attach",
                            IconName::Plus,
                            "Attach Cargo.toml",
                            &AttachCargoToml,
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.attach_cargo_toml(&AttachCargoToml, window, cx)
                        })),
                    )
                    .child(
                        button(
                            "cargo-detach",
                            IconName::Trash,
                            "Detach Selected Cargo Project",
                            &DetachCargoProject,
                        )
                        .disabled(!has_selected_project)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.detach_cargo_project(&DetachCargoProject, window, cx)
                        })),
                    )
                    .child(div().flex_1())
                    .child(
                        button(
                            "cargo-expand-all",
                            IconName::ChevronUpDown,
                            "Expand All",
                            &ExpandAllCargoNodes,
                        )
                        .disabled(!has_projects)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.expand_all(&ExpandAllCargoNodes, window, cx)
                        })),
                    )
                    .child(
                        button(
                            "cargo-collapse-all",
                            IconName::ChevronDownUp,
                            "Collapse All",
                            &CollapseAllCargoNodes,
                        )
                        .disabled(!has_projects)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.collapse_all(&CollapseAllCargoNodes, window, cx)
                        })),
                    ),
            )
            .child(
                h_flex()
                    .px_1()
                    .py_0p5()
                    .gap_1()
                    .rounded_sm()
                    .border_1()
                    .border_color(cx.theme().colors().border_variant)
                    .child(
                        Icon::new(IconName::MagnifyingGlass)
                            .size(IconSize::Small)
                            .color(Color::Muted),
                    )
                    .child(self.filter_editor.clone()),
            )
    }

    fn render_empty_state(&self, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .size_full()
            .p_4()
            .gap_2()
            .items_center()
            .justify_center()
            .child(Label::new(NO_PROJECTS_TEXT).color(Color::Muted))
            .child(
                Button::new("cargo-attach-empty", "Attach Cargo.toml").on_click(cx.listener(
                    |this, _, window, cx| this.attach_cargo_toml(&AttachCargoToml, window, cx),
                )),
            )
    }
}

impl Render for CargoPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut key_context = KeyContext::new_with_defaults(cx.platform_info().os);
        key_context.add(CARGO_PANEL_KEY);
        key_context.add("menu");

        let content = if self.tree.projects().is_empty() {
            self.render_empty_state(cx).into_any_element()
        } else if self.tree.entries().is_empty() {
            v_flex()
                .size_full()
                .p_4()
                .items_center()
                .child(Label::new("No matches").color(Color::Muted))
                .into_any_element()
        } else {
            div()
                .flex_1()
                .size_full()
                .child(
                    uniform_list(
                        "cargo-entries",
                        self.tree.entries().len(),
                        cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                            let entries = this.tree.entries()[range.clone()].to_vec();
                            range
                                .zip(entries)
                                .map(|(ix, entry)| this.render_entry(ix, &entry, cx))
                                .collect()
                        }),
                    )
                    .size_full()
                    .px_1()
                    .track_scroll(&self.scroll_handle),
                )
                .vertical_scrollbar_for(&self.scroll_handle, window, cx)
                .into_any_element()
        };

        v_flex()
            .id("cargo-panel")
            .key_context(key_context)
            .track_focus(&self.focus_handle)
            .size_full()
            .bg(cx.theme().colors().panel_background)
            .on_action(cx.listener(Self::select_next))
            .on_action(cx.listener(Self::select_previous))
            .on_action(cx.listener(Self::select_first))
            .on_action(cx.listener(Self::select_last))
            .on_action(cx.listener(Self::select_child))
            .on_action(cx.listener(Self::select_parent))
            .on_action(cx.listener(Self::confirm))
            .on_action(cx.listener(Self::refresh_all))
            .on_action(cx.listener(Self::attach_cargo_toml))
            .on_action(cx.listener(Self::detach_cargo_project))
            .on_action(cx.listener(Self::expand_all))
            .on_action(cx.listener(Self::collapse_all))
            .on_action(cx.listener(Self::enable_all_features))
            .on_action(cx.listener(Self::disable_all_features))
            .on_action(cx.listener(Self::run_selected_target))
            .on_action(cx.listener(Self::open_cargo_toml))
            .on_action(cx.listener(Self::open_crate_root))
            .child(self.render_toolbar(cx))
            .child(content)
            .children(self.context_menu.as_ref().map(|(menu, position, _)| {
                deferred(
                    anchored()
                        .position(*position)
                        .anchor(gpui::Anchor::TopLeft)
                        .child(menu.clone()),
                )
                .with_priority(1)
            }))
    }
}
