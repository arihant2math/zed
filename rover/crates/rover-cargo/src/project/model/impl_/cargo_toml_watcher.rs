//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/project/model/impl/CargoTomlWatcher.kt

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Weak};
use std::thread;
use std::time::{Duration, Instant};

use parking_lot::{Condvar, Mutex};

use camino::Utf8Path;
use rover_base::vfs::{VfsEvent, VfsEventKind, VfsPath};

use crate::cargo::CargoConstants;
use crate::project::model::CargoProjectsService;
use crate::project::workspace::PackageOrigin;

use super::CargoEventService;
use super::cargo_event_service::current_time_millis;

/// `org.rust.cargo.lock.update.delay.threshold`: changes of `Cargo.lock` that happen within this
/// many milliseconds after a `cargo metadata` call are attributed to that call and ignored.
pub(crate) static CARGO_LOCK_UPDATE_DELAY_THRESHOLD: AtomicU64 = AtomicU64::new(5000);

/// The name of the property changed by a rename.
pub const PROP_NAME: &str = "name";

const MAIN_RS_FILE: &str = "main.rs";

// These are paths and files names used by Cargo to infer targets without Cargo.toml
// https://github.com/rust-lang/cargo/blob/2c2e07f5cfc9a5de10854654bc1e8abd02ae7b4f/src/cargo/util/toml.rs#L50-L56
const IMPLICIT_TARGET_FILES: [&str; 3] = ["/build.rs", "/src/main.rs", "/src/lib.rs"];

const IMPLICIT_TARGET_DIRS: [&str; 4] = ["/src/bin", "/examples", "/tests", "/benches"];

/// A file system change, the equivalent of IntelliJ's `VFileEvent`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VFileEvent {
    pub path: VfsPath,
    pub kind: VFileEventKind,
    /// Whether the change was made by the IDE itself rather than externally.
    pub has_requestor: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VFileEventKind {
    Create,
    Delete,
    ContentChange,
    Move,
    Copy,
    PropertyChange {
        property_name: String,
        /// The path before the change; differs from the event path for renames.
        old_path: VfsPath,
    },
}

impl From<&VfsEvent> for VFileEvent {
    fn from(event: &VfsEvent) -> VFileEvent {
        let kind = match event.kind {
            VfsEventKind::Created => VFileEventKind::Create,
            VfsEventKind::Changed => VFileEventKind::ContentChange,
            VfsEventKind::Deleted => VFileEventKind::Delete,
        };
        VFileEvent {
            path: event.path.clone(),
            kind,
            has_requestor: false,
        }
    }
}

impl VFileEvent {
    fn path_ends_with(&self, suffix: &str) -> bool {
        self.path.as_str().ends_with(suffix)
            || matches!(
                &self.kind,
                VFileEventKind::PropertyChange { old_path, .. } if old_path.as_str().ends_with(suffix)
            )
    }
}

/// File changes listener, detecting changes inside the `Cargo.toml` files and creation of `*.rs`
/// files acting as automatic crate root.
pub struct CargoTomlWatcher {
    cargo_projects: Weak<dyn CargoProjectsService>,
    event_service: Weak<CargoEventService>,
    on_cargo_toml_change: Box<dyn Fn() + Send + Sync>,
}

impl CargoTomlWatcher {
    pub fn new(
        cargo_projects: Weak<dyn CargoProjectsService>,
        event_service: Weak<CargoEventService>,
        on_cargo_toml_change: impl Fn() + Send + Sync + 'static,
    ) -> CargoTomlWatcher {
        CargoTomlWatcher {
            cargo_projects,
            event_service,
            on_cargo_toml_change: Box::new(on_cargo_toml_change),
        }
    }

    pub fn after(&self, events: &[VFileEvent]) {
        if events.iter().any(|it| self.is_interesting(it)) {
            (self.on_cargo_toml_change)();
        }
    }

    fn is_interesting(&self, event: &VFileEvent) -> bool {
        let (Some(cargo_projects), Some(event_service)) =
            (self.cargo_projects.upgrade(), self.event_service.upgrade())
        else {
            return false;
        };
        if !CargoTomlWatcher::is_interesting_event(&event_service, event) {
            return false;
        }

        // Fixes https://github.com/intellij-rust/intellij-rust/issues/5621
        // For some reason, Cargo bumps modification time of `Cargo.toml` of `openid 0.4.0`
        // dependency on each `cargo metadata` invocation. Let's ignore changes in
        // `Cargo.toml`/`Cargo.lock` outside of a workspace
        if event.kind != VFileEventKind::ContentChange {
            return true;
        }
        let file = &event.path;
        let file_parent_path = Utf8Path::new(file.as_str()).parent();
        cargo_projects
            .find_package_for_file(file)
            .is_some_and(|it| it.origin() == PackageOrigin::Workspace)
            || cargo_projects
                .all_projects()
                .iter()
                .any(|it| it.manifest().parent() == file_parent_path)
    }

    pub fn is_interesting_event(event_service: &CargoEventService, event: &VFileEvent) -> bool {
        if event.path_ends_with(CargoConstants::MANIFEST_FILE) {
            return true;
        }
        if event.path_ends_with(CargoConstants::LOCK_FILE) {
            let path = event.path.as_str();
            let project_dir = Utf8Path::new(path).parent().unwrap_or(Utf8Path::new(""));
            let timestamp = event_service.extract_timestamp(project_dir).unwrap_or(0);
            // Non-null requestor means a change from IDE itself
            if event.has_requestor {
                return true;
            }
            let current = current_time_millis();
            let delay_threshold = CARGO_LOCK_UPDATE_DELAY_THRESHOLD.load(Ordering::Relaxed);
            let delay = current.saturating_sub(timestamp);
            return if delay > delay_threshold {
                tracing::info!(
                    "External change in {path}. Previous Cargo metadata call was {delay} ms before"
                );
                true
            } else {
                tracing::info!(
                    "Skip external change for {path}. Previous Cargo metadata call was {delay} ms before"
                );
                false
            };
        }
        match &event.kind {
            VFileEventKind::ContentChange => return false,
            VFileEventKind::PropertyChange { property_name, .. } if property_name != PROP_NAME => {
                return false;
            }
            _ => {}
        }
        if !event.path_ends_with(".rs") {
            return false;
        }
        if IMPLICIT_TARGET_FILES
            .iter()
            .any(|it| event.path_ends_with(it))
        {
            return true;
        }
        let parent = parent_path(event.path.as_str());
        let grand_parent = parent_path(parent);
        IMPLICIT_TARGET_DIRS.iter().any(|it| {
            parent.ends_with(it)
                || (event.path_ends_with(MAIN_RS_FILE) && grand_parent.ends_with(it))
        })
    }
}

/// Runs an action once a burst of [`RefreshDebouncer::schedule`] calls has been quiet for the
/// requested delay, e.g. a project refresh after the user stopped editing `Cargo.toml`.
pub struct RefreshDebouncer {
    shared: Arc<DebouncerShared>,
}

struct DebouncerShared {
    action: Box<dyn Fn() + Send + Sync>,
    deadline: Mutex<Option<Instant>>,
    rescheduled: Condvar,
}

impl RefreshDebouncer {
    pub fn new(action: impl Fn() + Send + Sync + 'static) -> RefreshDebouncer {
        RefreshDebouncer {
            shared: Arc::new(DebouncerShared {
                action: Box::new(action),
                deadline: Mutex::new(None),
                rescheduled: Condvar::new(),
            }),
        }
    }

    /// Runs the action after `delay`, unless the action is scheduled again in the meantime.
    /// A zero delay runs the action right away on the calling thread.
    pub fn schedule(&self, delay: Duration) {
        if delay.is_zero() {
            self.cancel();
            (self.shared.action)();
            return;
        }
        let mut deadline = self.shared.deadline.lock();
        let is_waiting = deadline.is_some();
        *deadline = Some(Instant::now() + delay);
        if is_waiting {
            self.shared.rescheduled.notify_all();
            return;
        }
        let shared = Arc::downgrade(&self.shared);
        let spawned = thread::Builder::new()
            .name("cargo-refresh-debouncer".to_owned())
            .spawn(move || wait_and_run(shared));
        if let Err(error) = spawned {
            tracing::error!("Failed to schedule a Cargo project refresh: {error}");
            *deadline = None;
        }
    }

    /// Whether the action is scheduled and has not run yet.
    pub fn is_pending(&self) -> bool {
        self.shared.deadline.lock().is_some()
    }

    pub fn cancel(&self) {
        if self.shared.deadline.lock().take().is_some() {
            self.shared.rescheduled.notify_all();
        }
    }
}

impl Drop for RefreshDebouncer {
    fn drop(&mut self) {
        self.cancel();
    }
}

fn wait_and_run(shared: Weak<DebouncerShared>) {
    loop {
        let Some(shared) = shared.upgrade() else {
            return;
        };
        let mut deadline = shared.deadline.lock();
        let Some(at) = *deadline else {
            return;
        };
        let now = Instant::now();
        if now >= at {
            *deadline = None;
            drop(deadline);
            (shared.action)();
            return;
        }
        shared.rescheduled.wait_for(&mut deadline, at - now);
    }
}

fn parent_path(path: &str) -> &str {
    path.rfind('/').map_or("", |index| &path[..index])
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROJECT: &str = "/src/proj";

    fn event(name: &str, kind: VFileEventKind, has_requestor: bool) -> VFileEvent {
        VFileEvent {
            path: VfsPath::new_memory(&format!("{PROJECT}/{name}")),
            kind,
            has_requestor,
        }
    }

    fn create(name: &str) -> VFileEvent {
        event(name, VFileEventKind::Create, false)
    }

    fn change(name: &str) -> VFileEvent {
        event(name, VFileEventKind::ContentChange, false)
    }

    fn rename(name: &str, new_name: &str) -> VFileEvent {
        let old_path = VfsPath::new_memory(&format!("{PROJECT}/{name}"));
        VFileEvent {
            path: old_path.parent().unwrap().join(new_name),
            kind: VFileEventKind::PropertyChange {
                property_name: PROP_NAME.to_owned(),
                old_path,
            },
            has_requestor: false,
        }
    }

    fn check_triggered(service: &CargoEventService, event: VFileEvent) {
        assert!(
            CargoTomlWatcher::is_interesting_event(service, &event),
            "Watcher ignored {event:?}"
        );
    }

    fn check_not_triggered(service: &CargoEventService, event: VFileEvent) {
        assert!(
            !CargoTomlWatcher::is_interesting_event(service, &event),
            "Watcher should have ignored {event:?}"
        );
    }

    #[test]
    fn debouncer_runs_once_after_quiet_period() {
        let (sender, receiver) = std::sync::mpsc::channel();
        let sender = Mutex::new(sender);
        let debouncer = RefreshDebouncer::new(move || sender.lock().send(()).unwrap());
        for _ in 0..5 {
            debouncer.schedule(Duration::from_millis(50));
            assert!(debouncer.is_pending());
        }
        receiver.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(receiver.recv_timeout(Duration::from_millis(200)).is_err());
        assert!(!debouncer.is_pending());

        debouncer.schedule(Duration::from_secs(60));
        debouncer.cancel();
        assert!(!debouncer.is_pending());
        debouncer.schedule(Duration::ZERO);
        receiver.try_recv().unwrap();
    }

    #[test]
    fn toml_modifications() {
        let service = CargoEventService::new();
        check_triggered(&service, create("Cargo.toml"));
        check_not_triggered(&service, create("Rustfmt.toml"));
        check_triggered(&service, change("Cargo.toml"));
        check_triggered(&service, rename("Cargo.toml", "Foo.toml"));
        check_triggered(&service, rename("Foo.toml", "Cargo.toml"));
    }

    #[test]
    fn lockfile_modifications() {
        let service = CargoEventService::new();
        check_triggered(&service, create("Cargo.lock"));
        check_triggered(&service, change("Cargo.lock"));
    }

    #[test]
    fn lockfile_modification_outside_just_after_metadata_call() {
        let service = CargoEventService::new();
        service.on_metadata_call(Utf8Path::new(PROJECT));
        check_not_triggered(&service, create("Cargo.lock"));
        check_triggered(&service, change("Cargo.lock"));
    }

    #[test]
    fn lockfile_modification_inside_just_after_metadata_call() {
        let service = CargoEventService::new();
        service.on_metadata_call(Utf8Path::new(PROJECT));
        check_triggered(&service, event("Cargo.lock", VFileEventKind::Create, true));
        check_triggered(
            &service,
            event("Cargo.lock", VFileEventKind::ContentChange, true),
        );
    }

    #[test]
    fn implicit_targets() {
        let service = CargoEventService::new();
        check_triggered(&service, create("src/bin/foo.rs"));
        check_not_triggered(&service, change("src/bin/foo.rs"));
        check_triggered(&service, create("src/bin/foo/main.rs"));
        check_triggered(&service, create("src/main.rs"));
        check_not_triggered(&service, create("prefix_src/main.rs"));
        check_triggered(&service, create("src/lib.rs"));
        check_not_triggered(&service, create("prefix_src/lib.rs"));
        check_not_triggered(&service, create("src/bar.rs"));
        check_triggered(&service, create("benches/foo.rs"));
        check_triggered(&service, create("examples/foo.rs"));
        check_triggered(&service, create("tests/foo.rs"));
        check_not_triggered(&service, create("prefix_tests/foo.rs"));
        check_triggered(&service, create("benches/foo/main.rs"));
        check_triggered(&service, create("examples/foo/main.rs"));
        check_triggered(&service, create("tests/foo/main.rs"));
        check_triggered(&service, create("build.rs"));
        check_not_triggered(&service, create("prefix_build.rs"));
    }

    #[test]
    fn event_properties() {
        let service = CargoEventService::new();
        check_not_triggered(&service, create("src/foo.rs"));
        check_triggered(&service, rename("src/foo.rs", "main.rs"));
        let path = VfsPath::new_memory(&format!("{PROJECT}/src/main.rs"));
        check_not_triggered(
            &service,
            VFileEvent {
                path: path.clone(),
                kind: VFileEventKind::PropertyChange {
                    property_name: "writable".to_owned(),
                    old_path: path,
                },
                has_requestor: false,
            },
        );
        check_triggered(&service, rename("src/main.rs", "foo.rs"));
    }
}
