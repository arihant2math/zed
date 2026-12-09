//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/notifications/NoCargoProjectNotificationProvider.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/notifications/MissingToolchainNotificationProvider.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/notifications/RsNotificationProvider.kt
//! Editor notification banners for missing Cargo projects, toolchain and stdlib.

use std::{
    future::Future,
    path::{Path, PathBuf},
};

use collections::HashMap;
use db::kvp::KeyValueStore;
use editor::Editor;
use gpui::{App, Context, Entity, EventEmitter, PathPromptOptions, Subscription, WeakEntity};
use lsp::LanguageServerId;
use project::{DirectoryLister, Project};
use ui::{Banner, prelude::*};
use util::ResultExt as _;
use workspace::{
    ItemHandle, OpenPathPromptMode, Toast, ToolbarItemEvent, ToolbarItemLocation, ToolbarItemView,
    Workspace, notifications::NotificationId,
};

use crate::{
    client::{ServerNotification, subscribe_to_server_notifications},
    linter_status::{open_rover_settings, request},
    protocol::{
        BannerInfo, BannerKind, CargoAttach, CargoManifestParams, ConfigureToolchain,
        ConfigureToolchainParams,
    },
};

const MANIFEST_FILE: &str = "Cargo.toml";

/// Remembers which `db::kvp` keys the user dismissed, caching reads.
pub(crate) struct DismissalStore {
    store: KeyValueStore,
    cache: HashMap<String, bool>,
}

impl DismissalStore {
    pub fn new(store: KeyValueStore) -> Self {
        Self {
            store,
            cache: HashMap::default(),
        }
    }

    pub fn global(cx: &App) -> Self {
        Self::new(KeyValueStore::global(cx))
    }

    pub fn is_dismissed(&mut self, key: &str) -> bool {
        if let Some(&dismissed) = self.cache.get(key) {
            return dismissed;
        }
        let dismissed = self.store.read_kvp(key).log_err().flatten().is_some();
        self.cache.insert(key.to_string(), dismissed);
        dismissed
    }

    /// Marks `key` as dismissed right away; the returned future persists it.
    pub fn dismiss(&mut self, key: String) -> impl Future<Output = anyhow::Result<()>> + use<> {
        self.cache.insert(key.clone(), true);
        let store = self.store.clone();
        async move { store.write_kvp(key, "1".to_string()).await }
    }
}

pub fn is_cargo_toml(path: &Path) -> bool {
    path.file_name().is_some_and(|name| name == MANIFEST_FILE)
}

/// Banners are only shown for Rust sources and Cargo manifests.
pub fn is_banner_target(path: &Path) -> bool {
    is_cargo_toml(path) || path.extension().is_some_and(|extension| extension == "rs")
}

/// Identifies a project by its visible worktree roots.
pub fn project_key<'a>(roots: impl IntoIterator<Item = &'a Path>) -> String {
    let mut roots: Vec<_> = roots
        .into_iter()
        .map(|root| root.to_string_lossy().into_owned())
        .collect();
    roots.sort();
    roots.join("\n")
}

/// The `db::kvp` key recording "Don't show again" for `kind` shown in `file` of project
/// `project_key`. Missing Cargo projects are dismissed per project, files outside Cargo projects
/// per file, and both toolchain problems together per project.
pub fn dismissal_key(kind: BannerKind, file: &Path, project_key: &str) -> String {
    match kind {
        BannerKind::NoCargoProjects => {
            format!("rover.banner.no_cargo_projects.dismissed:{project_key}")
        }
        BannerKind::FileNotInCargoProject => format!(
            "rover.banner.file_not_in_cargo_project.dismissed:{}",
            file.to_string_lossy()
        ),
        BannerKind::NoRustToolchain | BannerKind::NoAttachedStdlib => {
            format!("rover.banner.toolchain.dismissed:{project_key}")
        }
    }
}

fn priority(kind: BannerKind) -> u8 {
    match kind {
        BannerKind::NoRustToolchain => 0,
        BannerKind::NoCargoProjects => 1,
        BannerKind::FileNotInCargoProject => 2,
        BannerKind::NoAttachedStdlib => 3,
    }
}

fn applies_to(banner: &BannerInfo, file: &Path) -> bool {
    banner
        .uri
        .as_ref()
        .is_none_or(|uri| uri.to_file_path().is_ok_and(|path| path == file))
}

/// The banners to show above `file`, at most one per kind, most important first.
pub fn visible_banners<'a>(
    banners: impl IntoIterator<Item = (LanguageServerId, &'a BannerInfo)>,
    file: &Path,
    project_key: &str,
    mut is_dismissed: impl FnMut(&str) -> bool,
) -> Vec<(LanguageServerId, &'a BannerInfo)> {
    if !is_banner_target(file) {
        return Vec::new();
    }
    let mut visible: Vec<(LanguageServerId, &BannerInfo)> = Vec::new();
    for (server_id, banner) in banners {
        if visible.iter().any(|(_, shown)| shown.kind == banner.kind)
            || !applies_to(banner, file)
            || is_dismissed(&dismissal_key(banner.kind, file, project_key))
        {
            continue;
        }
        visible.push((server_id, banner));
    }
    visible.sort_by_key(|(_, banner)| priority(banner.kind));
    visible
}

fn default_message(kind: BannerKind) -> &'static str {
    match kind {
        BannerKind::NoCargoProjects => "No Cargo projects found",
        BannerKind::FileNotInCargoProject => "File does not belong to any known Cargo project",
        BannerKind::NoRustToolchain => "No Rust toolchain configured",
        BannerKind::NoAttachedStdlib => {
            "Can not attach stdlib sources automatically without rustup"
        }
    }
}

/// The manifest to attach for a path picked by the user: the file itself or the manifest inside
/// the picked directory.
pub fn manifest_for_selection(path: PathBuf) -> PathBuf {
    if is_cargo_toml(&path) {
        path
    } else {
        path.join(MANIFEST_FILE)
    }
}

/// Shows warnings above Rust and `Cargo.toml` editors when the `rover` server cannot analyze them
/// properly.
pub struct RoverNotificationBanner {
    workspace: WeakEntity<Workspace>,
    project: Entity<Project>,
    banners: HashMap<LanguageServerId, Vec<BannerInfo>>,
    active_file: Option<PathBuf>,
    dismissals: DismissalStore,
    _subscriptions: [Subscription; 2],
}

impl RoverNotificationBanner {
    pub fn new(workspace: &Workspace, cx: &mut Context<Self>) -> Self {
        let project = workspace.project().clone();
        let notifications =
            subscribe_to_server_notifications(&project, cx, |this, server_id, notification, cx| {
                match notification {
                    ServerNotification::BannerState(state) => {
                        this.banners.insert(server_id, state.banners);
                        this.update_location(cx);
                    }
                    ServerNotification::CargoProjectsChanged(_) => this.update_location(cx),
                    _ => {}
                }
            });
        let project_events = cx.subscribe(&project, |this, _, event, cx| {
            if let project::Event::LanguageServerRemoved(server_id) = event
                && this.banners.remove(server_id).is_some()
            {
                this.update_location(cx);
            }
        });
        Self {
            workspace: workspace.weak_handle(),
            project,
            banners: HashMap::default(),
            active_file: None,
            dismissals: DismissalStore::global(cx),
            _subscriptions: [notifications, project_events],
        }
    }

    fn project_key(&self, cx: &App) -> String {
        let roots: Vec<_> = self
            .project
            .read(cx)
            .visible_worktrees(cx)
            .map(|worktree| worktree.read(cx).abs_path())
            .collect();
        project_key(roots.iter().map(|root| root.as_ref()))
    }

    fn visible(&mut self, cx: &App) -> Vec<(LanguageServerId, BannerInfo)> {
        let Some(file) = self.active_file.as_deref() else {
            return Vec::new();
        };
        let project_key = self.project_key(cx);
        let dismissals = &mut self.dismissals;
        let mut servers: Vec<_> = self.banners.iter().collect();
        servers.sort_by_key(|(server_id, _)| **server_id);
        let banners = servers.into_iter().flat_map(|(server_id, banners)| {
            banners.iter().map(move |banner| (*server_id, banner))
        });
        visible_banners(banners, file, &project_key, |key| {
            dismissals.is_dismissed(key)
        })
        .into_iter()
        .map(|(server_id, banner)| (server_id, banner.clone()))
        .collect()
    }

    fn location(&mut self, cx: &App) -> ToolbarItemLocation {
        if self.visible(cx).is_empty() {
            ToolbarItemLocation::Hidden
        } else {
            ToolbarItemLocation::Secondary
        }
    }

    fn update_location(&mut self, cx: &mut Context<Self>) {
        let location = self.location(cx);
        cx.emit(ToolbarItemEvent::ChangeLocation(location));
        cx.notify();
    }

    fn dismiss(&mut self, kind: BannerKind, cx: &mut Context<Self>) {
        let Some(file) = self.active_file.as_deref() else {
            return;
        };
        let key = dismissal_key(kind, file, &self.project_key(cx));
        let write = self.dismissals.dismiss(key);
        cx.background_spawn(write).detach_and_log_err(cx);
        self.update_location(cx);
    }

    fn show_error(&self, message: String, cx: &mut App) {
        let Some(workspace) = self.workspace.upgrade() else {
            return;
        };
        workspace.update(cx, |workspace, cx| {
            workspace.show_toast(
                Toast::new(NotificationId::unique::<Self>(), message).autohide(),
                cx,
            );
        });
    }

    fn prompt_for_path(
        &self,
        options: PathPromptOptions,
        window: &mut Window,
        cx: &mut Context<Self>,
        on_selected: impl FnOnce(&mut Self, PathBuf, &mut Context<Self>) + 'static,
    ) {
        let Some(workspace) = self.workspace.upgrade() else {
            return;
        };
        let paths = workspace.update(cx, |workspace, cx| {
            let lister = DirectoryLister::Project(workspace.project().clone());
            workspace.prompt_for_open_path(
                options,
                lister,
                OpenPathPromptMode::SelectPath,
                window,
                cx,
            )
        });
        cx.spawn(async move |this, cx| {
            let Some(path) = paths
                .await
                .ok()
                .flatten()
                .and_then(|result| result.paths.into_iter().next())
            else {
                return Ok(());
            };
            this.update(cx, |this, cx| on_selected(this, path, cx))
        })
        .detach_and_log_err(cx);
    }

    fn attach_cargo_project(
        &mut self,
        server_id: LanguageServerId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(file) = self.active_file.clone().filter(|file| is_cargo_toml(file)) {
            self.attach_manifest(server_id, file, cx);
            return;
        }
        let options = PathPromptOptions {
            files: true,
            directories: true,
            multiple: false,
            prompt: Some("Select Cargo.toml".into()),
        };
        self.prompt_for_path(options, window, cx, move |this, path, cx| {
            this.attach_manifest(server_id, manifest_for_selection(path), cx);
        });
    }

    fn attach_manifest(
        &mut self,
        server_id: LanguageServerId,
        manifest: PathBuf,
        cx: &mut Context<Self>,
    ) {
        let params = CargoManifestParams {
            manifest_path: manifest.to_string_lossy().into_owned(),
        };
        let result = request::<CargoAttach>(&self.project, server_id, params, cx);
        cx.spawn(async move |this, cx| {
            let result = result.await?;
            if !result.attached {
                let message = result.error.unwrap_or_else(|| {
                    "This Cargo package is already a part of an attached workspace.".to_string()
                });
                this.update(cx, |this, cx| {
                    this.show_error(format!("Unable to attach Cargo project: {message}"), cx)
                })?;
            }
            anyhow::Ok(())
        })
        .detach_and_log_err(cx);
    }

    fn attach_stdlib(
        &mut self,
        server_id: LanguageServerId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let options = PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Select Rust Standard Library Sources".into()),
        };
        self.prompt_for_path(options, window, cx, move |this, path, cx| {
            let params = ConfigureToolchainParams {
                toolchain_path: None,
                explicit_path_to_stdlib: Some(path.to_string_lossy().into_owned()),
            };
            let result = request::<ConfigureToolchain>(&this.project, server_id, params, cx);
            cx.spawn(async move |this, cx| {
                let result = result.await?;
                if !result.valid {
                    let mut message = format!(
                        "Invalid Rust standard library source path: `{}`",
                        path.display()
                    );
                    if let Some(error) = result.error {
                        message = format!("{message}: {error}");
                    }
                    this.update(cx, |this, cx| this.show_error(message, cx))?;
                }
                anyhow::Ok(())
            })
            .detach_and_log_err(cx);
        });
    }

    fn render_banner(
        &self,
        server_id: LanguageServerId,
        banner: &BannerInfo,
        cx: &mut Context<Self>,
    ) -> Banner {
        let kind = banner.kind;
        let message = if banner.message.is_empty() {
            default_message(kind).to_string()
        } else {
            banner.message.clone()
        };
        let id = |name: &'static str| SharedString::from(format!("rover-banner-{kind:?}-{name}"));

        let action = match kind {
            BannerKind::NoCargoProjects | BannerKind::FileNotInCargoProject => {
                Button::new(id("attach"), "Attach Cargo.toml")
                    .label_size(LabelSize::Small)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.attach_cargo_project(server_id, window, cx)
                    }))
            }
            BannerKind::NoRustToolchain => Button::new(id("set-up"), "Set Up Toolchain")
                .label_size(LabelSize::Small)
                .on_click(|_, window, cx| open_rover_settings(window, cx)),
            BannerKind::NoAttachedStdlib => Button::new(id("attach"), "Attach Manually")
                .label_size(LabelSize::Small)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.attach_stdlib(server_id, window, cx)
                })),
        };

        Banner::new()
            .severity(Severity::Warning)
            .child(Label::new(message).mt_0p5())
            .action_slot(
                h_flex().gap_0p5().child(action).child(
                    Button::new(id("dismiss"), "Don't Show Again")
                        .label_size(LabelSize::Small)
                        .on_click(cx.listener(move |this, _, _, cx| this.dismiss(kind, cx))),
                ),
            )
    }
}

impl EventEmitter<ToolbarItemEvent> for RoverNotificationBanner {}

impl Render for RoverNotificationBanner {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let banners = self.visible(cx);
        v_flex().id("rover-notification-banner").gap_1().children(
            banners
                .iter()
                .map(|(server_id, banner)| self.render_banner(*server_id, banner, cx)),
        )
    }
}

impl ToolbarItemView for RoverNotificationBanner {
    fn set_active_pane_item(
        &mut self,
        active_pane_item: Option<&dyn ItemHandle>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> ToolbarItemLocation {
        self.active_file = active_pane_item
            .and_then(|item| item.act_as::<Editor>(cx))
            .and_then(|editor| editor.update(cx, |editor, cx| editor.target_file_abs_path(cx)));
        self.location(cx)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::protocol::BannerStateParams;
    use collections::HashSet;
    use db::{
        AppDatabase,
        sqlez::thread_safe_connection::{ThreadSafeConnection, locking_queue},
    };
    use lsp::Uri;
    use serde_json::json;

    pub(crate) fn test_store(name: &str) -> KeyValueStore {
        let connection = futures::executor::block_on(
            ThreadSafeConnection::builder::<KeyValueStore>(name, false)
                .with_write_queue_constructor(locking_queue())
                .build(),
        )
        .unwrap();
        KeyValueStore::from_app_db(&AppDatabase(connection))
    }

    fn path(path: &str) -> PathBuf {
        PathBuf::from(if cfg!(windows) {
            format!("C:{path}")
        } else {
            path.to_string()
        })
    }

    fn banner(kind: BannerKind, file: Option<&Path>) -> BannerInfo {
        BannerInfo {
            kind,
            uri: file.map(|file| Uri::from_file_path(file).unwrap()),
            message: String::new(),
        }
    }

    fn kinds(banners: &[(LanguageServerId, &BannerInfo)]) -> Vec<BannerKind> {
        banners.iter().map(|(_, banner)| banner.kind).collect()
    }

    #[test]
    fn banners_only_target_rust_files_and_manifests() {
        assert!(is_banner_target(&path("/p/src/main.rs")));
        assert!(is_banner_target(&path("/p/Cargo.toml")));
        assert!(!is_banner_target(&path("/p/Cargo.lock")));
        assert!(!is_banner_target(&path("/p/rust-toolchain.toml")));
        assert!(!is_banner_target(&path("/p/README.md")));

        let server = LanguageServerId(0);
        let no_projects = banner(BannerKind::NoCargoProjects, None);
        let all = [(server, &no_projects)];
        let shown = |file: &Path| visible_banners(all, file, "/p", |_| false).len();
        assert_eq!(shown(&path("/p/src/lib.rs")), 1);
        assert_eq!(shown(&path("/p/Cargo.toml")), 1);
        assert_eq!(shown(&path("/p/notes.txt")), 0);
    }

    #[test]
    fn banners_visibility_filtering() {
        let server = LanguageServerId(0);
        let main = path("/p/src/main.rs");
        let other = path("/p/src/other.rs");
        let not_in_project = banner(BannerKind::FileNotInCargoProject, Some(&other));
        let toolchain = banner(BannerKind::NoRustToolchain, None);
        let stdlib = banner(BannerKind::NoAttachedStdlib, None);
        let duplicate_toolchain = banner(BannerKind::NoRustToolchain, None);
        let all = [
            (server, &stdlib),
            (server, &not_in_project),
            (server, &toolchain),
            (LanguageServerId(1), &duplicate_toolchain),
        ];

        let shown = visible_banners(all, &main, "/p", |_| false);
        assert_eq!(
            kinds(&shown),
            [BannerKind::NoRustToolchain, BannerKind::NoAttachedStdlib]
        );
        assert_eq!(shown[0].0, server);

        let shown = visible_banners(all, &other, "/p", |_| false);
        assert_eq!(
            kinds(&shown),
            [
                BannerKind::NoRustToolchain,
                BannerKind::FileNotInCargoProject,
                BannerKind::NoAttachedStdlib,
            ]
        );

        let dismissed: HashSet<String> = [dismissal_key(BannerKind::NoRustToolchain, &other, "/p")]
            .into_iter()
            .collect();
        let shown = visible_banners(all, &other, "/p", |key| dismissed.contains(key));
        assert_eq!(kinds(&shown), [BannerKind::FileNotInCargoProject]);
    }

    #[test]
    fn banners_dismissal_scopes() {
        let main = path("/p/src/main.rs");
        let lib = path("/p/src/lib.rs");
        let key = |kind, file: &Path, project: &str| dismissal_key(kind, file, project);

        assert_eq!(
            key(BannerKind::NoCargoProjects, &main, "/p"),
            key(BannerKind::NoCargoProjects, &lib, "/p")
        );
        assert_ne!(
            key(BannerKind::NoCargoProjects, &main, "/p"),
            key(BannerKind::NoCargoProjects, &main, "/q")
        );
        assert_ne!(
            key(BannerKind::FileNotInCargoProject, &main, "/p"),
            key(BannerKind::FileNotInCargoProject, &lib, "/p")
        );
        assert_eq!(
            key(BannerKind::NoRustToolchain, &main, "/p"),
            key(BannerKind::NoAttachedStdlib, &lib, "/p")
        );
        assert_ne!(
            key(BannerKind::NoRustToolchain, &main, "/p"),
            key(BannerKind::NoCargoProjects, &main, "/p")
        );

        assert_eq!(
            project_key([Path::new("/b"), Path::new("/a")]),
            project_key([Path::new("/a"), Path::new("/b")])
        );
    }

    #[test]
    fn banners_dismissal_persists() {
        let db = test_store("banners-dismissal-persists");
        let main = path("/p/src/main.rs");
        let lib = path("/p/src/lib.rs");
        let not_in_project = banner(BannerKind::FileNotInCargoProject, None);
        let all = [(LanguageServerId(0), &not_in_project)];

        let mut dismissals = DismissalStore::new(db.clone());
        assert_eq!(
            visible_banners(all, &main, "/p", |key| dismissals.is_dismissed(key)).len(),
            1
        );
        let key = dismissal_key(BannerKind::FileNotInCargoProject, &main, "/p");
        let write = dismissals.dismiss(key.clone());
        assert!(dismissals.is_dismissed(&key));
        futures::executor::block_on(write).unwrap();

        let mut reloaded = DismissalStore::new(db);
        assert!(visible_banners(all, &main, "/p", |key| reloaded.is_dismissed(key)).is_empty());
        assert_eq!(
            visible_banners(all, &lib, "/p", |key| reloaded.is_dismissed(key)).len(),
            1
        );
    }

    #[test]
    fn banners_parse_server_state() {
        let state: BannerStateParams = serde_json::from_value(json!({
            "banners": [
                { "kind": "noCargoProjects", "message": "No Cargo projects found" },
                { "kind": "noAttachedStdlib", "message": "" },
            ]
        }))
        .unwrap();
        assert_eq!(state.banners[0].kind, BannerKind::NoCargoProjects);
        assert_eq!(state.banners[0].message, "No Cargo projects found");
        assert_eq!(
            default_message(state.banners[1].kind),
            "Can not attach stdlib sources automatically without rustup"
        );
    }

    #[test]
    fn banners_manifest_selection() {
        assert_eq!(
            manifest_for_selection(path("/p/Cargo.toml")),
            path("/p/Cargo.toml")
        );
        assert_eq!(manifest_for_selection(path("/p")), path("/p/Cargo.toml"));
        assert!(is_cargo_toml(&path("/p/Cargo.toml")));
        assert!(!is_cargo_toml(&path("/p/cargo.toml")));
    }
}
