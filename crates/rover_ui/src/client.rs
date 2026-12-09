//! Access to the `rover` language server for a project, workspace, editor or buffer.

use anyhow::{Context as _, Result};
use editor::Editor;
use gpui::{App, AppContext as _, Context, Entity, Subscription, Task};
use language::Buffer;
use lsp::LanguageServerId;
use project::{
    Project,
    lsp_store::{LspStoreEvent, rover_ext::ROVER_SERVER_NAME},
};
use rpc::proto::update_language_server::Variant;
use serde_json::Value;
use util::ResultExt as _;
use workspace::Workspace;

use crate::protocol::{
    BannerState, BannerStateParams, CargoProjectsChanged, CargoProjectsChangedParams,
    ConsoleOutput, ConsoleOutputParams, LinterStatusChanged, LinterStatusParams, RoverNotification,
    RoverRequest, SuggestedRefactoringChanged, SuggestedRefactoringUpdate,
};

/// A handle for sending `rover/*` requests and notifications to one running `rover` server.
#[derive(Clone)]
pub struct RoverClient {
    project: Entity<Project>,
    server_id: LanguageServerId,
}

impl RoverClient {
    /// Finds the `rover` server attached to `buffer`, or the project's only `rover` server.
    pub fn for_project(
        project: &Entity<Project>,
        buffer: Option<&Entity<Buffer>>,
        cx: &App,
    ) -> Option<Self> {
        let server_id = project
            .read(cx)
            .find_rover_server_id(buffer.map(|buffer| buffer.read(cx)), cx)?;
        Some(Self {
            project: project.clone(),
            server_id,
        })
    }

    pub fn for_buffer(
        project: &Entity<Project>,
        buffer: &Entity<Buffer>,
        cx: &App,
    ) -> Option<Self> {
        Self::for_project(project, Some(buffer), cx)
    }

    /// Prefers the server of the workspace's active editor, falling back to the project's only
    /// `rover` server.
    pub fn for_workspace(workspace: &Workspace, cx: &App) -> Option<Self> {
        let buffer = workspace
            .active_item_as::<Editor>(cx)
            .and_then(|editor| editor.read(cx).active_buffer(cx));
        Self::for_project(workspace.project(), buffer.as_ref(), cx)
    }

    pub fn for_editor(editor: &Editor, cx: &App) -> Option<Self> {
        let project = editor.project()?;
        Self::for_project(project, editor.active_buffer(cx).as_ref(), cx)
    }

    pub fn server_id(&self) -> LanguageServerId {
        self.server_id
    }

    pub fn project(&self) -> &Entity<Project> {
        &self.project
    }

    pub fn request<R: RoverRequest>(&self, params: R::Params, cx: &App) -> Task<Result<R::Result>> {
        let params = serde_json::to_value(params)
            .with_context(|| format!("serializing params of {}", R::METHOD));
        let response = params.map(|params| {
            self.project.read(cx).request_custom_lsp(
                self.server_id,
                R::METHOD.to_string(),
                params,
                cx,
            )
        });
        cx.background_spawn(async move {
            let value = response?.await?;
            serde_json::from_value(value)
                .with_context(|| format!("parsing response of {}", R::METHOD))
        })
    }

    pub fn notify<N: RoverNotification>(&self, params: N::Params, cx: &App) -> Task<Result<()>> {
        let params = serde_json::to_value(params)
            .with_context(|| format!("serializing params of {}", N::METHOD));
        let notification = params.map(|params| {
            self.project.read(cx).notify_custom_lsp(
                self.server_id,
                N::METHOD.to_string(),
                params,
                cx,
            )
        });
        cx.background_spawn(async move { notification?.await })
    }
}

/// A server-to-client `rover/*` notification with its payload parsed.
#[derive(Clone, Debug, PartialEq)]
pub enum ServerNotification {
    CargoProjectsChanged(CargoProjectsChangedParams),
    BannerState(BannerStateParams),
    LinterStatus(LinterStatusParams),
    SuggestedRefactoring(SuggestedRefactoringUpdate),
    ConsoleOutput(ConsoleOutputParams),
}

/// The method and raw JSON payload of a custom notification sent by the `rover` server.
pub fn raw_notification(event: &LspStoreEvent) -> Option<(LanguageServerId, &str, Value)> {
    let LspStoreEvent::LanguageServerUpdate {
        language_server_id,
        name,
        message: Variant::CustomNotification(notification),
    } = event
    else {
        return None;
    };
    if name.as_ref().is_some_and(|name| *name != ROVER_SERVER_NAME) {
        return None;
    }
    let params = if notification.params_json.is_empty() {
        Ok(Value::Null)
    } else {
        serde_json::from_str(&notification.params_json)
    };
    let params = params
        .with_context(|| format!("parsing JSON params of {}", notification.method))
        .log_err()?;
    Some((*language_server_id, notification.method.as_str(), params))
}

/// Parses `event` as notification `N`, returning `None` if it is something else.
pub fn parse_notification<N: RoverNotification>(
    event: &LspStoreEvent,
) -> Option<Result<(LanguageServerId, N::Params)>> {
    let (server_id, method, params) = raw_notification(event)?;
    if method != N::METHOD {
        return None;
    }
    let params =
        serde_json::from_value(params).with_context(|| format!("parsing params of {}", N::METHOD));
    Some(params.map(|params| (server_id, params)))
}

/// Parses `event` as any of the notifications `rover-lsp` sends to the client.
pub fn parse_server_notification(
    event: &LspStoreEvent,
) -> Option<Result<(LanguageServerId, ServerNotification)>> {
    let (server_id, method, params) = raw_notification(event)?;
    let notification = match method {
        CargoProjectsChanged::METHOD => {
            parse_params(method, params).map(ServerNotification::CargoProjectsChanged)
        }
        BannerState::METHOD => parse_params(method, params).map(ServerNotification::BannerState),
        LinterStatusChanged::METHOD => {
            parse_params(method, params).map(ServerNotification::LinterStatus)
        }
        SuggestedRefactoringChanged::METHOD => {
            parse_params(method, params).map(ServerNotification::SuggestedRefactoring)
        }
        ConsoleOutput::METHOD => {
            parse_params(method, params).map(ServerNotification::ConsoleOutput)
        }
        _ => return None,
    };
    Some(notification.map(|notification| (server_id, notification)))
}

fn parse_params<T: serde::de::DeserializeOwned>(method: &str, params: Value) -> Result<T> {
    serde_json::from_value(params).with_context(|| format!("parsing params of {method}"))
}

/// Calls `callback` for every notification the project's `rover` servers send to the client.
/// Notifications that fail to parse are logged and skipped.
pub fn subscribe_to_server_notifications<T: 'static>(
    project: &Entity<Project>,
    cx: &mut Context<T>,
    mut callback: impl FnMut(&mut T, LanguageServerId, ServerNotification, &mut Context<T>) + 'static,
) -> Subscription {
    let lsp_store = project.read(cx).lsp_store();
    cx.subscribe(&lsp_store, move |this, _, event, cx| {
        if let Some((server_id, notification)) =
            parse_server_notification(event).and_then(|parsed| parsed.log_err())
        {
            callback(this, server_id, notification, cx);
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{LinterTool, RunFlycheck};
    use lsp::LanguageServerName;
    use rpc::proto;
    use serde_json::json;

    fn event(name: Option<&'static str>, method: &str, params_json: &str) -> LspStoreEvent {
        LspStoreEvent::LanguageServerUpdate {
            language_server_id: LanguageServerId(3),
            name: name.map(LanguageServerName::new_static),
            message: Variant::CustomNotification(proto::CustomNotification {
                method: method.to_string(),
                params_json: params_json.to_string(),
            }),
        }
    }

    #[test]
    fn parses_server_notifications() {
        let event = event(
            Some("rover"),
            "rover/linterStatus",
            &json!({
                "tool": "clippy",
                "runOnTheFly": true,
                "inProgress": true,
                "slowRunWarning": true,
            })
            .to_string(),
        );
        let (server_id, notification) = parse_server_notification(&event).unwrap().unwrap();
        assert_eq!(server_id, LanguageServerId(3));
        let ServerNotification::LinterStatus(status) = notification else {
            panic!("expected linter status");
        };
        assert_eq!(status.tool, LinterTool::Clippy);
        assert!(status.slow_run_warning);

        let (_, params) = parse_notification::<LinterStatusChanged>(&event)
            .unwrap()
            .unwrap();
        assert_eq!(params, status);
        assert!(parse_notification::<BannerState>(&event).is_none());
    }

    #[test]
    fn ignores_other_servers_and_methods() {
        let params = json!({ "projectCount": 1 }).to_string();
        assert!(
            parse_server_notification(&event(
                Some("rust-analyzer"),
                "rover/cargoProjectsChanged",
                &params
            ))
            .is_none()
        );
        assert!(
            parse_server_notification(&event(Some("rover"), "rover/unknown", &params)).is_none()
        );
        assert!(
            parse_server_notification(&event(None, "rover/cargoProjectsChanged", &params))
                .is_some()
        );
        assert!(
            parse_notification::<RunFlycheck>(&event(Some("rover"), "rover/linterStatus", "{}"))
                .is_none()
        );
        assert!(
            parse_server_notification(&LspStoreEvent::LanguageServerRemoved(LanguageServerId(3)))
                .is_none()
        );
    }

    #[test]
    fn reports_malformed_params() {
        let malformed = event(
            Some("rover"),
            "rover/cargoProjectsChanged",
            r#"{"projectCount":"x"}"#,
        );
        assert!(parse_server_notification(&malformed).unwrap().is_err());
        assert!(
            parse_server_notification(&event(Some("rover"), "rover/cargoProjectsChanged", "{oops"))
                .is_none()
        );
    }
}
