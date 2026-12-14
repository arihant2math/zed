use anyhow::{Context as _, Result, anyhow};
use client::TypedEnvelope;
use gpui::{App, AppContext as _, AsyncApp, Entity, Task, WeakEntity};
use language::{Buffer, ServerHealth};
use lsp::{LanguageServer, LanguageServerId, LanguageServerName};
use rpc::proto;
use serde_json::Value;
use settings::Settings as _;

use crate::{
    LspStore, LspStoreEvent, Project, lsp_store::rust_analyzer_ext::RUST_ANALYZER_NAME,
    project_settings::ProjectSettings,
};

pub const ROVER_SERVER_NAME: LanguageServerName = LanguageServerName::new_static("rover");

/// Server-to-client notifications sent by `rover-lsp` that are surfaced as
/// [`proto::update_language_server::Variant::CustomNotification`] updates.
pub const ROVER_CUSTOM_NOTIFICATIONS: &[&str] = &[
    "rover/cargoProjectsChanged",
    "rover/bannerState",
    "rover/linterStatus",
    "rover/suggestedRefactoring",
    "rover/consoleOutput",
];

/// Whether the server is one of the supported Rust language servers.
pub fn is_rust_lsp_server(name: &LanguageServerName) -> bool {
    *name == ROVER_SERVER_NAME || *name == RUST_ANALYZER_NAME
}

pub fn register_notifications(lsp_store: WeakEntity<LspStore>, language_server: &LanguageServer) {
    let name = language_server.name();
    if name != ROVER_SERVER_NAME {
        return;
    }
    let server_id = language_server.server_id();

    for &method in ROVER_CUSTOM_NOTIFICATIONS {
        let lsp_store = lsp_store.clone();
        let name = name.clone();
        language_server
            .on_raw_notification(method, move |params, cx| {
                lsp_store
                    .update(cx, |_, cx| {
                        cx.emit(LspStoreEvent::LanguageServerUpdate {
                            language_server_id: server_id,
                            name: Some(name.clone()),
                            message: proto::update_language_server::Variant::CustomNotification(
                                proto::CustomNotification {
                                    method: method.to_owned(),
                                    params_json: params.to_string(),
                                },
                            ),
                        });
                    })
                    .ok();
            })
            .detach();
    }
}

/// The part of an `experimental/serverStatus` message Zed shows in its activity indicator.
///
/// `rover-lsp` also reports a healthy, quiescent state with a summary of the loaded workspace,
/// which belongs in the log only: Zed shows every status message as a warning.
pub(crate) fn displayed_status_message(
    name: &LanguageServerName,
    health: &ServerHealth,
    quiescent: bool,
    message: Option<String>,
) -> Option<String> {
    if *name == ROVER_SERVER_NAME && *health == ServerHealth::Ok && quiescent {
        None
    } else {
        message
    }
}

/// Finds the language server to use for the given buffer, trying `names` in order.
///
/// Servers attached to the buffer take precedence. Otherwise, the first name with running
/// servers in the project wins, provided there is exactly one such server.
pub(crate) fn find_language_server(
    project: &Project,
    buffer: Option<&Buffer>,
    names: &[LanguageServerName],
    cx: &App,
) -> Option<LanguageServerId> {
    if let Some(buffer) = buffer
        && let Some(server_id) = names
            .iter()
            .find_map(|name| project.language_server_id_for_name(buffer, name, cx))
    {
        return Some(server_id);
    }

    names.iter().find_map(|name| {
        let mut server_ids = project
            .language_server_statuses(cx)
            .filter(|(_, status)| status.name == *name)
            .map(|(server_id, _)| server_id);
        let server_id = server_ids.next()?;
        Some(server_ids.next().is_none().then_some(server_id))
    })?
}

fn parse_json(json: &str) -> serde_json::Result<Value> {
    if json.is_empty() {
        Ok(Value::Null)
    } else {
        serde_json::from_str(json)
    }
}

impl LspStore {
    /// Sends an arbitrary request to the language server, proxying it to the host for remote projects.
    pub fn request_custom(
        &self,
        server_id: LanguageServerId,
        method: String,
        params: Value,
        cx: &App,
    ) -> Task<Result<Value>> {
        if let Some((upstream_client, project_id)) = self.upstream_client() {
            let request = upstream_client.request(proto::LspExtCustomRequest {
                project_id,
                language_server_id: server_id.to_proto(),
                method: method.clone(),
                params_json: params.to_string(),
                is_notification: false,
            });
            cx.background_spawn(async move {
                let response = request
                    .await
                    .with_context(|| format!("proxying custom LSP request {method}"))?;
                parse_json(&response.result_json)
                    .with_context(|| format!("deserializing {method} response"))
            })
        } else if let Some(local) = self.as_local() {
            let Some(server) = local.language_server_for_id(server_id) else {
                return Task::ready(Err(anyhow!("language server {server_id} not found")));
            };
            let request_timeout = ProjectSettings::get_global(cx)
                .global_lsp_settings
                .get_request_timeout();
            let request = server.request_raw(&method, params, request_timeout);
            cx.background_spawn(async move {
                request
                    .await
                    .into_response()
                    .with_context(|| format!("custom LSP request {method}"))
            })
        } else {
            Task::ready(Err(anyhow!("no upstream client and not local")))
        }
    }

    /// Sends an arbitrary notification to the language server, proxying it to the host for remote projects.
    pub fn notify_custom(
        &self,
        server_id: LanguageServerId,
        method: String,
        params: Value,
        cx: &App,
    ) -> Task<Result<()>> {
        if let Some((upstream_client, project_id)) = self.upstream_client() {
            let request = upstream_client.request(proto::LspExtCustomRequest {
                project_id,
                language_server_id: server_id.to_proto(),
                method: method.clone(),
                params_json: params.to_string(),
                is_notification: true,
            });
            cx.background_spawn(async move {
                request
                    .await
                    .with_context(|| format!("proxying custom LSP notification {method}"))?;
                Ok(())
            })
        } else if let Some(local) = self.as_local() {
            let Some(server) = local.language_server_for_id(server_id) else {
                return Task::ready(Err(anyhow!("language server {server_id} not found")));
            };
            Task::ready(
                server
                    .notify_raw(&method, params)
                    .with_context(|| format!("custom LSP notification {method}")),
            )
        } else {
            Task::ready(Err(anyhow!("no upstream client and not local")))
        }
    }

    pub(super) async fn handle_lsp_ext_custom_request(
        lsp_store: Entity<Self>,
        envelope: TypedEnvelope<proto::LspExtCustomRequest>,
        cx: AsyncApp,
    ) -> Result<proto::LspExtCustomResponse> {
        let proto::LspExtCustomRequest {
            language_server_id,
            method,
            params_json,
            is_notification,
            ..
        } = envelope.payload;
        let server_id = LanguageServerId::from_proto(language_server_id);
        let params =
            parse_json(&params_json).with_context(|| format!("deserializing {method} params"))?;

        let result = if is_notification {
            lsp_store
                .read_with(&cx, |lsp_store, cx| {
                    lsp_store.notify_custom(server_id, method, params, cx)
                })
                .await?;
            Value::Null
        } else {
            lsp_store
                .read_with(&cx, |lsp_store, cx| {
                    lsp_store.request_custom(server_id, method, params, cx)
                })
                .await?
        };

        Ok(proto::LspExtCustomResponse {
            result_json: result.to_string(),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use fs::FakeFs;
    use futures::StreamExt as _;
    use gpui::TestAppContext;
    use language::{FakeLspAdapter, Language, LanguageConfig, LanguageMatcher};
    use lsp::FakeLanguageServer;
    use parking_lot::Mutex;
    use serde_json::json;
    use settings::SettingsStore;
    use util::path;

    use super::*;
    use crate::lsp_store::OpenLspBufferHandle;

    enum Echo {}

    impl lsp::request::Request for Echo {
        type Params = Value;
        type Result = Value;
        const METHOD: &'static str = "rover/echo";
    }

    enum Ping {}

    impl lsp::notification::Notification for Ping {
        type Params = Value;
        const METHOD: &'static str = "rover/ping";
    }

    fn init_test(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let settings_store = SettingsStore::test(cx);
            cx.set_global(settings_store);
            release_channel::init(semver::Version::new(0, 0, 0), cx);
        });
    }

    fn rust_lang() -> Arc<Language> {
        Arc::new(Language::new(
            LanguageConfig {
                name: "Rust".into(),
                matcher: LanguageMatcher {
                    path_suffixes: vec!["rs".into()],
                    ..Default::default()
                }
                .into(),
                ..Default::default()
            },
            None,
        ))
    }

    async fn project_with_servers(
        server_names: &[&'static str],
        cx: &mut TestAppContext,
    ) -> (
        Entity<Project>,
        Entity<Buffer>,
        OpenLspBufferHandle,
        Vec<FakeLanguageServer>,
    ) {
        init_test(cx);
        let fs = FakeFs::new(cx.executor());
        fs.insert_tree(
            path!("/dir"),
            json!({ "src": { "main.rs": "fn main() {}" } }),
        )
        .await;
        let project = Project::test(fs, [path!("/dir").as_ref()], cx).await;
        let language_registry = project.read_with(cx, |project, _| project.languages().clone());
        language_registry.add(rust_lang());
        let mut fake_server_streams = server_names
            .iter()
            .map(|&name| {
                language_registry.register_fake_lsp(
                    "Rust",
                    FakeLspAdapter {
                        name,
                        ..FakeLspAdapter::default()
                    },
                )
            })
            .collect::<Vec<_>>();
        let (buffer, handle) = project
            .update(cx, |project, cx| {
                project.open_local_buffer_with_lsp(path!("/dir/src/main.rs"), cx)
            })
            .await
            .unwrap();
        let mut fake_servers = Vec::new();
        for stream in &mut fake_server_streams {
            fake_servers.push(stream.next().await.unwrap());
        }
        cx.executor().run_until_parked();
        (project, buffer, handle, fake_servers)
    }

    #[test]
    fn test_displayed_status_message() {
        let message = || Some("Loaded 1 Cargo project(s), 12 files".to_owned());
        let shown = |name, health, quiescent| {
            displayed_status_message(&name, &health, quiescent, message())
        };
        assert_eq!(shown(ROVER_SERVER_NAME, ServerHealth::Ok, true), None);
        assert_eq!(shown(ROVER_SERVER_NAME, ServerHealth::Ok, false), message());
        assert_eq!(
            shown(ROVER_SERVER_NAME, ServerHealth::Warning, true),
            message()
        );
        assert_eq!(shown(RUST_ANALYZER_NAME, ServerHealth::Ok, true), message());
    }

    #[gpui::test]
    async fn test_rover_ext_local_request_and_notify(cx: &mut TestAppContext) {
        let (project, buffer, _handle, fake_servers) = project_with_servers(&["rover"], cx).await;
        let [mut fake_server] = <[_; 1]>::try_from(fake_servers).ok().unwrap();
        let server_id = fake_server.server.server_id();

        let found = project.read_with(cx, |project, cx| {
            (
                project.find_rover_server_id(Some(buffer.read(cx)), cx),
                project.find_rover_server_id(None, cx),
            )
        });
        assert_eq!(found, (Some(server_id), Some(server_id)));

        fake_server.set_request_handler::<Echo, _, _>(|params, _| async move {
            Ok(json!({ "echo": params }))
        });
        let response = project
            .read_with(cx, |project, cx| {
                project.request_custom_lsp(
                    server_id,
                    "rover/echo".to_string(),
                    json!({ "recursive": true }),
                    cx,
                )
            })
            .await
            .unwrap();
        assert_eq!(response, json!({ "echo": { "recursive": true } }));

        project
            .read_with(cx, |project, cx| {
                project.notify_custom_lsp(
                    server_id,
                    "rover/ping".to_string(),
                    json!({ "seq": 1 }),
                    cx,
                )
            })
            .await
            .unwrap();
        assert_eq!(
            fake_server.receive_notification::<Ping>().await,
            json!({ "seq": 1 })
        );

        let missing_server = LanguageServerId(server_id.0 + 100);
        let (request, notification) = project.read_with(cx, |project, cx| {
            (
                project.request_custom_lsp(
                    missing_server,
                    "rover/echo".to_string(),
                    Value::Null,
                    cx,
                ),
                project.notify_custom_lsp(
                    missing_server,
                    "rover/ping".to_string(),
                    Value::Null,
                    cx,
                ),
            )
        });
        assert!(request.await.is_err());
        assert!(notification.await.is_err());
    }

    #[gpui::test]
    async fn test_rover_ext_custom_request_handler(cx: &mut TestAppContext) {
        let (project, _buffer, _handle, fake_servers) = project_with_servers(&["rover"], cx).await;
        let [mut fake_server] = <[_; 1]>::try_from(fake_servers).ok().unwrap();
        let server_id = fake_server.server.server_id();
        let lsp_store = project.read_with(cx, |project, _| project.lsp_store());

        let envelope = |method: &str, params_json: &str, is_notification| TypedEnvelope {
            sender_id: proto::PeerId::default(),
            original_sender_id: None,
            message_id: 0,
            payload: proto::LspExtCustomRequest {
                project_id: 0,
                language_server_id: server_id.to_proto(),
                method: method.to_string(),
                params_json: params_json.to_string(),
                is_notification,
            },
            received_at: std::time::Instant::now(),
        };

        fake_server.set_request_handler::<Echo, _, _>(|params, _| async move {
            Ok(json!({ "echo": params }))
        });
        let response = LspStore::handle_lsp_ext_custom_request(
            lsp_store.clone(),
            envelope("rover/echo", r#"{"step":2}"#, false),
            cx.to_async(),
        )
        .await
        .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&response.result_json).unwrap(),
            json!({ "echo": { "step": 2 } })
        );

        let response = LspStore::handle_lsp_ext_custom_request(
            lsp_store.clone(),
            envelope("rover/ping", r#"{"seq":7}"#, true),
            cx.to_async(),
        )
        .await
        .unwrap();
        assert_eq!(response.result_json, "null");
        assert_eq!(
            fake_server.receive_notification::<Ping>().await,
            json!({ "seq": 7 })
        );

        assert!(
            LspStore::handle_lsp_ext_custom_request(
                lsp_store,
                envelope("rover/echo", "{not json", false),
                cx.to_async(),
            )
            .await
            .is_err()
        );
    }

    #[gpui::test]
    async fn test_rover_ext_custom_notification_events(cx: &mut TestAppContext) {
        let (project, _buffer, _handle, fake_servers) =
            project_with_servers(&["rover", "rust-analyzer"], cx).await;
        let [rover, rust_analyzer] = <[_; 2]>::try_from(fake_servers).ok().unwrap();
        let rover_id = rover.server.server_id();
        let lsp_store = project.read_with(cx, |project, _| project.lsp_store());

        let notifications = Arc::new(Mutex::new(Vec::new()));
        let _subscription = cx.update(|cx| {
            let notifications = notifications.clone();
            cx.subscribe(&lsp_store, move |_, event, _| {
                if let LspStoreEvent::LanguageServerUpdate {
                    language_server_id,
                    name,
                    message:
                        proto::update_language_server::Variant::CustomNotification(notification),
                } = event
                {
                    notifications.lock().push((
                        *language_server_id,
                        name.clone(),
                        notification.method.clone(),
                        serde_json::from_str::<Value>(&notification.params_json).unwrap(),
                    ));
                }
            })
        });

        rover
            .server
            .notify_raw(
                "rover/linterStatus",
                json!({ "tool": "clippy", "inProgress": true }),
            )
            .unwrap();
        rover
            .server
            .notify_raw("rover/cargoProjectsChanged", json!({ "projectCount": 2 }))
            .unwrap();
        rover
            .server
            .notify_raw("rover/notAdvertised", json!({}))
            .unwrap();
        rust_analyzer
            .server
            .notify_raw("rover/bannerState", json!({ "banners": [] }))
            .unwrap();
        cx.executor().run_until_parked();

        assert_eq!(
            *notifications.lock(),
            vec![
                (
                    rover_id,
                    Some(ROVER_SERVER_NAME),
                    "rover/linterStatus".to_string(),
                    json!({ "tool": "clippy", "inProgress": true }),
                ),
                (
                    rover_id,
                    Some(ROVER_SERVER_NAME),
                    "rover/cargoProjectsChanged".to_string(),
                    json!({ "projectCount": 2 }),
                ),
            ]
        );
    }

    #[gpui::test]
    async fn test_rover_ext_server_lookup_prefers_rover(cx: &mut TestAppContext) {
        let (project, buffer, _handle, fake_servers) =
            project_with_servers(&["rust-analyzer", "rover"], cx).await;
        let [rust_analyzer, rover] = <[_; 2]>::try_from(fake_servers).ok().unwrap();
        let rover_id = rover.server.server_id();
        let rust_analyzer_id = rust_analyzer.server.server_id();
        assert_ne!(rover_id, rust_analyzer_id);

        assert!(is_rust_lsp_server(&ROVER_SERVER_NAME));
        assert!(is_rust_lsp_server(&RUST_ANALYZER_NAME));
        assert!(!is_rust_lsp_server(&LanguageServerName::new_static(
            "clangd"
        )));

        project.read_with(cx, |project, cx| {
            let names = [ROVER_SERVER_NAME, RUST_ANALYZER_NAME];
            assert_eq!(
                find_language_server(project, Some(buffer.read(cx)), &names, cx),
                Some(rover_id)
            );
            assert_eq!(
                find_language_server(project, None, &names, cx),
                Some(rover_id)
            );
            assert_eq!(
                find_language_server(project, None, &[RUST_ANALYZER_NAME], cx),
                Some(rust_analyzer_id)
            );
            assert_eq!(
                find_language_server(
                    project,
                    None,
                    &[LanguageServerName::new_static("clangd"), RUST_ANALYZER_NAME],
                    cx
                ),
                Some(rust_analyzer_id)
            );
        });
    }
}
