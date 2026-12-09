//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/status/RsExternalLinterWidget.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/notifications/RsExternalLinterSlowRunNotifier.kt
//! External linter status bar widget and slow-run notification.

use anyhow::{Context as _, Result};
use collections::HashMap;
use editor::Editor;
use gpui::{Anchor, App, AppContext as _, Context, Entity, Subscription, Task, WeakEntity, Window};
use language::Buffer;
use lsp::LanguageServerId;
use project::{
    Project, ProjectItem as _, ProjectPath,
    lsp_store::{rover_ext::ROVER_SERVER_NAME, rust_analyzer_ext},
};
use ui::{
    CommonAnimationExt as _, ContextMenu, PopoverMenu, PopoverMenuHandle, Tooltip, prelude::*,
};
use util::ResultExt as _;
use workspace::{
    HideStatusItem, ItemHandle, StatusItemView, Workspace,
    notifications::{NotificationId, simple_message_notification::MessageNotification},
};

use crate::{
    RoverClient,
    actions::{
        CancelExternalLinter, ClearLinterDiagnostics, OpenRoverSettings, RunExternalLinter,
        ToggleRunExternalLinterOnTheFly, UseCargoCheck, UseClippy,
    },
    banners::DismissalStore,
    client::{ServerNotification, subscribe_to_server_notifications},
    protocol::{
        ConfigureLinter, ConfigureLinterParams, ConfigureLinterResult, EmptyParams,
        GetLinterStatus, LinterStatusParams, LinterStatusResult, LinterTool, RoverRequest,
    },
};

/// The `db::kvp` key that records the user's "Don't show again" choice for the slow-run warning.
pub const SLOW_RUN_DISMISSED_KEY: &str = "rover.external_linter.slow_run.dismissed";

const SLOW_RUN_MESSAGE: &str = "Low performance due to Rust external linter";

pub fn tool_title(tool: LinterTool) -> &'static str {
    match tool {
        LinterTool::CargoCheck => "Cargo Check",
        LinterTool::Clippy => "Clippy",
    }
}

/// What the status bar icon conveys about the external linter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinterIndicator {
    /// On-the-fly analysis is turned off.
    Off,
    InProgress,
    Idle,
}

/// The external linter state reported by one `rover` server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinterState {
    pub tool: LinterTool,
    pub run_on_the_fly: bool,
    pub in_progress: bool,
    pub last_duration_ms: Option<u64>,
    pub slow_run_warning: bool,
}

impl LinterState {
    pub fn indicator(&self) -> LinterIndicator {
        if !self.run_on_the_fly {
            LinterIndicator::Off
        } else if self.in_progress {
            LinterIndicator::InProgress
        } else {
            LinterIndicator::Idle
        }
    }

    pub fn tooltip(&self) -> String {
        let title = tool_title(self.tool);
        if self.in_progress {
            format!("{title} is in progress")
        } else {
            let status = if self.run_on_the_fly { "on" } else { "off" };
            format!("{title} on-the-fly analysis is turned {status}")
        }
    }
}

impl From<LinterStatusParams> for LinterState {
    fn from(params: LinterStatusParams) -> Self {
        Self {
            tool: params.tool,
            run_on_the_fly: params.run_on_the_fly,
            in_progress: params.in_progress,
            last_duration_ms: params.last_duration_ms,
            slow_run_warning: params.slow_run_warning,
        }
    }
}

impl From<LinterStatusResult> for LinterState {
    fn from(result: LinterStatusResult) -> Self {
        Self {
            tool: result.tool,
            run_on_the_fly: result.run_on_the_fly,
            in_progress: result.in_progress,
            last_duration_ms: result.last_duration_ms,
            slow_run_warning: false,
        }
    }
}

/// The latest linter state of every running `rover` server.
#[derive(Debug, Default)]
pub struct LinterStatuses {
    servers: HashMap<LanguageServerId, LinterState>,
}

impl LinterStatuses {
    pub fn get(&self, server_id: LanguageServerId) -> Option<&LinterState> {
        self.servers.get(&server_id)
    }

    /// The only server with a known state, if there is exactly one.
    pub fn single(&self) -> Option<LanguageServerId> {
        let mut ids = self.servers.keys();
        let id = *ids.next()?;
        ids.next().is_none().then_some(id)
    }

    /// Records a `rover/linterStatus` notification. Returns whether the slow-run warning has just
    /// been raised and should be shown to the user, unless `dismissed`.
    pub fn apply_notification(
        &mut self,
        server_id: LanguageServerId,
        params: LinterStatusParams,
        dismissed: bool,
    ) -> bool {
        let state = LinterState::from(params);
        let already_warned = self
            .servers
            .get(&server_id)
            .is_some_and(|previous| previous.slow_run_warning);
        let warn = state.slow_run_warning && state.run_on_the_fly && !already_warned && !dismissed;
        self.servers.insert(server_id, state);
        warn
    }

    /// Records the response to `rover/linter/status`. A state already delivered by a notification
    /// is newer and wins.
    pub fn apply_fetched(&mut self, server_id: LanguageServerId, result: LinterStatusResult) {
        self.servers
            .entry(server_id)
            .or_insert_with(|| result.into());
    }

    pub fn apply_configured(&mut self, server_id: LanguageServerId, result: ConfigureLinterResult) {
        if let Some(state) = self.servers.get_mut(&server_id) {
            state.tool = result.tool;
            state.run_on_the_fly = result.run_on_the_fly;
        }
    }

    pub fn remove(&mut self, server_id: LanguageServerId) {
        self.servers.remove(&server_id);
    }
}

/// Sends `R` to a specific `rover` server of `project`.
pub(crate) fn request<R: RoverRequest>(
    project: &Entity<Project>,
    server_id: LanguageServerId,
    params: R::Params,
    cx: &App,
) -> Task<Result<R::Result>> {
    let response = serde_json::to_value(params)
        .with_context(|| format!("serializing params of {}", R::METHOD))
        .map(|params| {
            project
                .read(cx)
                .request_custom_lsp(server_id, R::METHOD.to_string(), params, cx)
        });
    cx.background_spawn(async move {
        let value = response?.await?;
        serde_json::from_value(value).with_context(|| format!("parsing response of {}", R::METHOD))
    })
}

/// Opens the user settings file, where the `lsp.rover` section configures the server.
pub(crate) fn open_rover_settings(window: &mut Window, cx: &mut App) {
    if let Some(action) = cx.build_action("zed::OpenSettingsFile", None).log_err() {
        window.dispatch_action(action, cx);
    }
}

#[derive(Clone, Copy)]
enum FlycheckCommand {
    Run,
    Cancel,
    Clear,
}

fn send_flycheck_command(
    command: FlycheckCommand,
    project: Entity<Project>,
    buffer_path: Option<ProjectPath>,
    cx: &mut App,
) {
    let task = match command {
        FlycheckCommand::Run => rust_analyzer_ext::run_flycheck(project, buffer_path, cx),
        FlycheckCommand::Cancel => rust_analyzer_ext::cancel_flycheck(project, buffer_path, cx),
        FlycheckCommand::Clear => rust_analyzer_ext::clear_flycheck(project, buffer_path, cx),
    };
    task.detach_and_log_err(cx);
}

fn active_buffer_path(workspace: &Workspace, cx: &App) -> Option<ProjectPath> {
    let editor = workspace.active_item_as::<Editor>(cx)?;
    let buffer = editor.read(cx).active_buffer(cx)?;
    buffer.read(cx).project_path(cx)
}

/// Registers the external linter actions on every workspace.
pub fn init(cx: &mut App) {
    cx.observe_new(|workspace: &mut Workspace, _, _| {
        workspace
            .register_action(|workspace, _: &ToggleRunExternalLinterOnTheFly, _, cx| {
                let Some(client) = RoverClient::for_workspace(workspace, cx) else {
                    return;
                };
                let status = client.request::<GetLinterStatus>(EmptyParams {}, cx);
                cx.spawn(async move |_, cx| {
                    let status = status.await?;
                    let params = ConfigureLinterParams {
                        tool: None,
                        run_on_the_fly: Some(!status.run_on_the_fly),
                    };
                    cx.update(|cx| client.request::<ConfigureLinter>(params, cx))
                        .await?;
                    anyhow::Ok(())
                })
                .detach_and_log_err(cx);
            })
            .register_action(|workspace, _: &UseCargoCheck, _, cx| {
                configure_from_workspace(workspace, LinterTool::CargoCheck, cx);
            })
            .register_action(|workspace, _: &UseClippy, _, cx| {
                configure_from_workspace(workspace, LinterTool::Clippy, cx);
            })
            .register_action(|workspace, _: &RunExternalLinter, _, cx| {
                flycheck_from_workspace(workspace, FlycheckCommand::Run, cx);
            })
            .register_action(|workspace, _: &CancelExternalLinter, _, cx| {
                flycheck_from_workspace(workspace, FlycheckCommand::Cancel, cx);
            })
            .register_action(|workspace, _: &ClearLinterDiagnostics, _, cx| {
                flycheck_from_workspace(workspace, FlycheckCommand::Clear, cx);
            })
            .register_action(|_, _: &OpenRoverSettings, window, cx| {
                open_rover_settings(window, cx);
            });
    })
    .detach();
}

fn configure_from_workspace(workspace: &Workspace, tool: LinterTool, cx: &mut App) {
    let Some(client) = RoverClient::for_workspace(workspace, cx) else {
        return;
    };
    let params = ConfigureLinterParams {
        tool: Some(tool),
        run_on_the_fly: None,
    };
    client
        .request::<ConfigureLinter>(params, cx)
        .detach_and_log_err(cx);
}

fn flycheck_from_workspace(workspace: &Workspace, command: FlycheckCommand, cx: &mut App) {
    let buffer_path = active_buffer_path(workspace, cx);
    send_flycheck_command(command, workspace.project().clone(), buffer_path, cx);
}

/// Shows the external linter of the active `rover` server in the status bar.
pub struct RoverLinterStatusItem {
    workspace: WeakEntity<Workspace>,
    project: Entity<Project>,
    statuses: LinterStatuses,
    active_buffer: Option<WeakEntity<Buffer>>,
    dismissals: DismissalStore,
    popover_menu_handle: PopoverMenuHandle<ContextMenu>,
    _subscriptions: [Subscription; 2],
}

impl RoverLinterStatusItem {
    pub fn new(workspace: &Workspace, cx: &mut Context<Self>) -> Self {
        let project = workspace.project().clone();
        let notifications =
            subscribe_to_server_notifications(&project, cx, |this, server_id, notification, cx| {
                if let ServerNotification::LinterStatus(params) = notification {
                    this.handle_status(server_id, params, cx);
                }
            });
        let project_events = cx.subscribe(&project, |this, _, event, cx| match event {
            project::Event::LanguageServerAdded(server_id, name, _)
                if *name == ROVER_SERVER_NAME =>
            {
                this.fetch_status(*server_id, cx);
            }
            project::Event::LanguageServerRemoved(server_id) => {
                this.statuses.remove(*server_id);
                cx.notify();
            }
            _ => {}
        });

        let mut this = Self {
            workspace: workspace.weak_handle(),
            project: project.clone(),
            statuses: LinterStatuses::default(),
            active_buffer: None,
            dismissals: DismissalStore::global(cx),
            popover_menu_handle: PopoverMenuHandle::default(),
            _subscriptions: [notifications, project_events],
        };
        let running: Vec<_> = project
            .read(cx)
            .language_server_statuses(cx)
            .filter(|(_, status)| status.name == ROVER_SERVER_NAME)
            .map(|(server_id, _)| server_id)
            .collect();
        for server_id in running {
            this.fetch_status(server_id, cx);
        }
        this
    }

    fn fetch_status(&mut self, server_id: LanguageServerId, cx: &mut Context<Self>) {
        let status = request::<GetLinterStatus>(&self.project, server_id, EmptyParams {}, cx);
        cx.spawn(async move |this, cx| {
            let status = status.await?;
            this.update(cx, |this, cx| {
                this.statuses.apply_fetched(server_id, status);
                cx.notify();
            })
        })
        .detach_and_log_err(cx);
    }

    fn handle_status(
        &mut self,
        server_id: LanguageServerId,
        params: LinterStatusParams,
        cx: &mut Context<Self>,
    ) {
        let dismissed = self.dismissals.is_dismissed(SLOW_RUN_DISMISSED_KEY);
        if self
            .statuses
            .apply_notification(server_id, params, dismissed)
        {
            self.show_slow_run_warning(server_id, cx);
        }
        cx.notify();
    }

    fn show_slow_run_warning(&mut self, server_id: LanguageServerId, cx: &mut Context<Self>) {
        let Some(workspace) = self.workspace.upgrade() else {
            return;
        };
        let this = cx.weak_entity();
        let id = NotificationId::composite::<Self>(("slow-run", server_id.0));
        workspace.update(cx, |workspace, cx| {
            workspace.show_notification(id, cx, |cx| {
                cx.new(|cx| {
                    let disable = this.clone();
                    let dont_show_again = this;
                    MessageNotification::new(SLOW_RUN_MESSAGE, cx)
                        .primary_message("Disable")
                        .primary_on_click(move |_, cx| {
                            disable
                                .update(cx, |this, cx| {
                                    let params = ConfigureLinterParams {
                                        tool: None,
                                        run_on_the_fly: Some(false),
                                    };
                                    this.configure(server_id, params, cx);
                                })
                                .ok();
                        })
                        .secondary_message("Don't Show Again")
                        .secondary_on_click(move |_, cx| {
                            dont_show_again
                                .update(cx, |this, cx| {
                                    let write =
                                        this.dismissals.dismiss(SLOW_RUN_DISMISSED_KEY.to_string());
                                    cx.background_spawn(write).detach_and_log_err(cx);
                                })
                                .ok();
                        })
                        .show_suppress_button(false)
                })
            });
        });
    }

    fn configure(
        &mut self,
        server_id: LanguageServerId,
        params: ConfigureLinterParams,
        cx: &mut Context<Self>,
    ) {
        let result = request::<ConfigureLinter>(&self.project, server_id, params, cx);
        cx.spawn(async move |this, cx| {
            let result = result.await?;
            this.update(cx, |this, cx| {
                this.statuses.apply_configured(server_id, result);
                cx.notify();
            })
        })
        .detach_and_log_err(cx);
    }

    fn active_buffer_path(&self, cx: &App) -> Option<ProjectPath> {
        let buffer = self.active_buffer.as_ref()?.upgrade()?;
        buffer.read(cx).project_path(cx)
    }

    /// The server whose state is displayed: the one attached to the active buffer, or the only
    /// running one.
    fn displayed_server(&self, cx: &App) -> Option<LanguageServerId> {
        let buffer = self.active_buffer.as_ref().and_then(WeakEntity::upgrade);
        self.project
            .read(cx)
            .find_rover_server_id(buffer.as_ref().map(|buffer| buffer.read(cx)), cx)
            .filter(|server_id| self.statuses.get(*server_id).is_some())
            .or_else(|| self.statuses.single())
    }

    fn build_menu(
        &mut self,
        server_id: LanguageServerId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<ContextMenu>> {
        let state = self.statuses.get(server_id)?.clone();
        let this = cx.weak_entity();
        let configure = move |params: ConfigureLinterParams| {
            let this = this.clone();
            move |_: &mut Window, cx: &mut App| {
                this.update(cx, |this, cx| this.configure(server_id, params.clone(), cx))
                    .ok();
            }
        };
        let project = self.project.clone();
        let buffer_path = self.active_buffer_path(cx);
        let flycheck = move |command: FlycheckCommand| {
            let project = project.clone();
            let buffer_path = buffer_path.clone();
            move |_: &mut Window, cx: &mut App| {
                send_flycheck_command(command, project.clone(), buffer_path.clone(), cx)
            }
        };

        Some(ContextMenu::build(window, cx, |menu, _, _| {
            menu.header("Rust External Linter")
                .toggleable_entry(
                    "Run External Linter on the Fly",
                    state.run_on_the_fly,
                    IconPosition::Start,
                    None,
                    configure(ConfigureLinterParams {
                        tool: None,
                        run_on_the_fly: Some(!state.run_on_the_fly),
                    }),
                )
                .separator()
                .toggleable_entry(
                    "Use Cargo Check",
                    state.tool == LinterTool::CargoCheck,
                    IconPosition::Start,
                    None,
                    configure(ConfigureLinterParams {
                        tool: Some(LinterTool::CargoCheck),
                        run_on_the_fly: None,
                    }),
                )
                .toggleable_entry(
                    "Use Clippy",
                    state.tool == LinterTool::Clippy,
                    IconPosition::Start,
                    None,
                    configure(ConfigureLinterParams {
                        tool: Some(LinterTool::Clippy),
                        run_on_the_fly: None,
                    }),
                )
                .separator()
                .entry(
                    "Run External Linter Now",
                    None,
                    flycheck(FlycheckCommand::Run),
                )
                .when(state.in_progress, |menu| {
                    menu.entry(
                        "Cancel Running Linter",
                        None,
                        flycheck(FlycheckCommand::Cancel),
                    )
                })
                .entry(
                    "Clear Linter Diagnostics",
                    None,
                    flycheck(FlycheckCommand::Clear),
                )
                .separator()
                .entry("Open Rover Settings", None, open_rover_settings)
        }))
    }
}

impl Render for RoverLinterStatusItem {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(server_id) = self.displayed_server(cx) else {
            return div().into_any_element();
        };
        let Some(state) = self.statuses.get(server_id) else {
            return div().into_any_element();
        };

        let indicator = state.indicator();
        let icon = Icon::new(IconName::Settings).size(IconSize::Small);
        let icon = match indicator {
            LinterIndicator::Off => icon.color(Color::Muted),
            LinterIndicator::InProgress => icon.color(Color::Accent).with_rotate_animation(2),
            LinterIndicator::Idle => icon.color(Color::Default),
        };
        let button = Button::new("rover-linter-status", tool_title(state.tool))
            .label_size(LabelSize::Small)
            .when(indicator == LinterIndicator::Off, |button| {
                button.color(Color::Muted)
            })
            .start_icon(icon);
        let tooltip = state.tooltip();
        let this = cx.weak_entity();

        div()
            .child(
                PopoverMenu::new("rover-linter-menu")
                    .menu(move |window, cx| {
                        this.update(cx, |this, cx| this.build_menu(server_id, window, cx))
                            .ok()
                            .flatten()
                    })
                    .anchor(Anchor::BottomLeft)
                    .with_handle(self.popover_menu_handle.clone())
                    .trigger_with_tooltip(button, Tooltip::text(tooltip)),
            )
            .into_any_element()
    }
}

impl StatusItemView for RoverLinterStatusItem {
    fn set_active_pane_item(
        &mut self,
        active_pane_item: Option<&dyn ItemHandle>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.active_buffer = active_pane_item
            .and_then(|item| item.act_as::<Editor>(cx))
            .and_then(|editor| editor.read(cx).active_buffer(cx))
            .map(|buffer| buffer.downgrade());
        cx.notify();
    }

    fn hide_setting(&self, _: &App) -> Option<HideStatusItem> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::banners::tests::test_store;

    fn status(tool: LinterTool, run_on_the_fly: bool, in_progress: bool) -> LinterStatusParams {
        LinterStatusParams {
            tool,
            run_on_the_fly,
            in_progress,
            last_duration_ms: None,
            slow_run_warning: false,
        }
    }

    fn slow(params: LinterStatusParams) -> LinterStatusParams {
        LinterStatusParams {
            slow_run_warning: true,
            last_duration_ms: Some(12_000),
            ..params
        }
    }

    #[test]
    fn indicator_and_tooltip_follow_status() {
        let mut state = LinterState::from(status(LinterTool::CargoCheck, true, false));
        assert_eq!(state.indicator(), LinterIndicator::Idle);
        assert_eq!(
            state.tooltip(),
            "Cargo Check on-the-fly analysis is turned on"
        );

        state.in_progress = true;
        assert_eq!(state.indicator(), LinterIndicator::InProgress);
        assert_eq!(state.tooltip(), "Cargo Check is in progress");

        state.run_on_the_fly = false;
        assert_eq!(state.indicator(), LinterIndicator::Off);
        assert_eq!(state.tooltip(), "Cargo Check is in progress");

        state.in_progress = false;
        state.tool = LinterTool::Clippy;
        assert_eq!(state.indicator(), LinterIndicator::Off);
        assert_eq!(state.tooltip(), "Clippy on-the-fly analysis is turned off");
        assert_eq!(tool_title(LinterTool::Clippy), "Clippy");
    }

    #[test]
    fn status_transitions() {
        let server = LanguageServerId(1);
        let mut statuses = LinterStatuses::default();
        assert_eq!(statuses.single(), None);

        statuses.apply_fetched(
            server,
            LinterStatusResult {
                tool: LinterTool::CargoCheck,
                run_on_the_fly: true,
                in_progress: false,
                last_duration_ms: None,
            },
        );
        assert_eq!(statuses.single(), Some(server));
        assert_eq!(
            statuses.get(server).unwrap().indicator(),
            LinterIndicator::Idle
        );

        assert!(!statuses.apply_notification(
            server,
            status(LinterTool::CargoCheck, true, true),
            false
        ));
        assert_eq!(
            statuses.get(server).unwrap().indicator(),
            LinterIndicator::InProgress
        );

        // A late response to the initial request must not override a newer notification.
        statuses.apply_fetched(
            server,
            LinterStatusResult {
                tool: LinterTool::CargoCheck,
                run_on_the_fly: true,
                in_progress: false,
                last_duration_ms: None,
            },
        );
        assert!(statuses.get(server).unwrap().in_progress);

        statuses.apply_configured(
            server,
            ConfigureLinterResult {
                tool: LinterTool::Clippy,
                run_on_the_fly: false,
            },
        );
        let state = statuses.get(server).unwrap();
        assert_eq!(state.tool, LinterTool::Clippy);
        assert_eq!(state.indicator(), LinterIndicator::Off);

        let other = LanguageServerId(2);
        statuses.apply_notification(other, status(LinterTool::Clippy, true, false), false);
        assert_eq!(statuses.single(), None);
        statuses.remove(server);
        assert_eq!(statuses.single(), Some(other));
        assert!(statuses.get(server).is_none());
    }

    #[test]
    fn slow_run_warning_is_raised_once_per_episode() {
        let server = LanguageServerId(1);
        let mut statuses = LinterStatuses::default();
        let base = status(LinterTool::CargoCheck, true, false);

        assert!(!statuses.apply_notification(server, base.clone(), false));
        assert!(statuses.apply_notification(server, slow(base.clone()), false));
        assert!(!statuses.apply_notification(server, slow(base.clone()), false));
        assert!(!statuses.apply_notification(server, base.clone(), false));
        assert!(statuses.apply_notification(server, slow(base.clone()), false));

        let other = LanguageServerId(2);
        assert!(!statuses.apply_notification(other, slow(base), true));
        let off = status(LinterTool::CargoCheck, false, false);
        assert!(!statuses.apply_notification(LanguageServerId(3), slow(off), false));
    }

    #[test]
    fn slow_run_dismissal_persists() {
        let db = test_store("linter-status-slow-run-dismissal");
        let mut dismissals = DismissalStore::new(db.clone());
        assert!(!dismissals.is_dismissed(SLOW_RUN_DISMISSED_KEY));
        futures::executor::block_on(dismissals.dismiss(SLOW_RUN_DISMISSED_KEY.to_string()))
            .unwrap();
        assert!(dismissals.is_dismissed(SLOW_RUN_DISMISSED_KEY));

        let mut reloaded = DismissalStore::new(db);
        let dismissed = reloaded.is_dismissed(SLOW_RUN_DISMISSED_KEY);
        assert!(dismissed);

        let server = LanguageServerId(1);
        let mut statuses = LinterStatuses::default();
        let params = slow(status(LinterTool::Clippy, true, false));
        assert!(!statuses.apply_notification(server, params, dismissed));
        assert!(statuses.get(server).unwrap().slow_run_warning);
    }
}
