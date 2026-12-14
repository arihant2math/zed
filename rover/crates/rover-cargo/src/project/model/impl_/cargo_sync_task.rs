//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/project/model/impl/CargoSyncTask.kt

use std::any::Any;
use std::panic::{self, AssertUnwindSafe};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use camino::{Utf8Path, Utf8PathBuf};
use rover_base::bundle::RsBundle;
use rover_base::cancel::{CancellationToken, Cancelled, check_canceled};
use rover_base::openapiext::{ProcessListener, ProcessOutputType, TaskResult};
use rover_base::stdext::FutureError;
use rover_base::task_queue::{RsTask, TaskType};
use rustc_hash::{FxHashMap, FxHashSet};

use crate::cargo::{CargoConfig, CargoConstants, NormalizedBuildTargets, cfg_affecting_rustflags};
use crate::project::model::{
    CargoProject, CargoProjectsFuture, ProcessProgressListener, RustcInfo, UpdateStatus,
};
use crate::project::workspace::{CargoWorkspace, PackageOrigin, StandardLibrary};
use crate::toolchain::impl_::RustcVersion;
use crate::toolchain::tools::{
    BuildScriptsOptions, CargoCallType, CargoExt, ProjectDescriptionStatus, RustcExt, Rustup,
    RustupExt, StdlibCargoInProject,
};
use crate::toolchain::{ProjectToolchain, RsToolchainBase, project_toolchain};
use crate::util::{DownloadResult, UnitTestRustcCacheService};

use super::CargoProjectsServiceImpl;

/// Identifies a node of the sync progress tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SyncProgressId(u64);

impl SyncProgressId {
    fn next() -> SyncProgressId {
        static NEXT_ID: AtomicU64 = AtomicU64::new(0);
        SyncProgressId(NEXT_ID.fetch_add(1, Ordering::Relaxed))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MessageKind {
    Error,
    Warning,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SyncResult {
    Success,
    Failed { message: Option<String> },
    Cancelled,
}

/// A progress event of a Cargo sync, the equivalent of the events shown in IntelliJ's sync view.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SyncEvent {
    Started {
        id: SyncProgressId,
        parent_id: Option<SyncProgressId>,
        title: String,
    },
    Progress {
        id: SyncProgressId,
        text: String,
    },
    Output {
        id: SyncProgressId,
        text: String,
        output_type: ProcessOutputType,
    },
    Message {
        id: SyncProgressId,
        title: String,
        message: String,
        kind: MessageKind,
    },
    Finished {
        id: SyncProgressId,
        result: SyncResult,
    },
    /// The text of the progress indicator of the whole sync task.
    IndicatorText {
        text: String,
    },
}

pub type SyncEventSink = Arc<dyn Fn(&SyncEvent) + Send + Sync>;

/// A node of the sync progress tree, the equivalent of IntelliJ's `BuildProgress`.
#[derive(Clone)]
pub struct SyncProgress {
    id: SyncProgressId,
    sink: SyncEventSink,
}

impl SyncProgress {
    pub fn start(sink: SyncEventSink, title: &str) -> SyncProgress {
        SyncProgress::start_with_parent(sink, None, title)
    }

    fn start_with_parent(
        sink: SyncEventSink,
        parent_id: Option<SyncProgressId>,
        title: &str,
    ) -> SyncProgress {
        let progress = SyncProgress {
            id: SyncProgressId::next(),
            sink,
        };
        progress.emit(SyncEvent::Started {
            id: progress.id,
            parent_id,
            title: title.to_owned(),
        });
        progress
    }

    pub fn id(&self) -> SyncProgressId {
        self.id
    }

    pub fn start_child_progress(&self, title: &str) -> SyncProgress {
        SyncProgress::start_with_parent(self.sink.clone(), Some(self.id), title)
    }

    pub fn progress(&self, text: &str) {
        self.emit(SyncEvent::Progress {
            id: self.id,
            text: text.to_owned(),
        });
    }

    pub fn output(&self, text: &str, output_type: ProcessOutputType) {
        self.emit(SyncEvent::Output {
            id: self.id,
            text: text.to_owned(),
            output_type,
        });
    }

    pub fn message(&self, title: &str, message: &str, kind: MessageKind) {
        self.emit(SyncEvent::Message {
            id: self.id,
            title: title.to_owned(),
            message: message.to_owned(),
            kind,
        });
    }

    pub fn finish(&self) {
        self.finished(SyncResult::Success);
    }

    pub fn fail(&self) {
        self.finished(SyncResult::Failed { message: None });
    }

    pub fn fail_with_message(&self, message: &str) {
        self.finished(SyncResult::Failed {
            message: Some(message.to_owned()),
        });
    }

    pub fn cancel(&self) {
        self.finished(SyncResult::Cancelled);
    }

    fn finished(&self, result: SyncResult) {
        self.emit(SyncEvent::Finished {
            id: self.id,
            result,
        });
    }

    fn emit(&self, event: SyncEvent) {
        (self.sink)(&event);
    }
}

/// Reloads the given Cargo projects: queries the toolchain, runs `cargo metadata` and fetches
/// the standard library.
pub struct CargoSyncTask {
    service: Arc<CargoProjectsServiceImpl>,
    cargo_projects: Vec<Arc<CargoProject>>,
    /// The manifests of the projects to reload; the other up-to-date projects are kept as is.
    /// `None` reloads all projects.
    only: Option<FxHashSet<Utf8PathBuf>>,
    result: CargoProjectsFuture,
}

impl CargoSyncTask {
    pub fn new(
        service: Arc<CargoProjectsServiceImpl>,
        cargo_projects: Vec<Arc<CargoProject>>,
        result: CargoProjectsFuture,
    ) -> CargoSyncTask {
        CargoSyncTask {
            service,
            cargo_projects,
            only: None,
            result,
        }
    }

    /// Reloads only the projects with the given manifests and the projects that are not up to
    /// date, e.g. after a project was attached.
    pub fn with_only(mut self, manifests: FxHashSet<Utf8PathBuf>) -> CargoSyncTask {
        self.only = Some(manifests);
        self
    }

    fn needs_sync(&self, cargo_project: &CargoProject) -> bool {
        self.only.as_ref().is_none_or(|only| {
            only.contains(cargo_project.manifest())
                || cargo_project.merged_status() != UpdateStatus::UpToDate
        })
    }

    fn do_run(
        &self,
        indicator: &CancellationToken,
        sync_progress: &SyncProgress,
    ) -> Vec<Arc<CargoProject>> {
        let Some(toolchain) = self.service.toolchain() else {
            sync_progress.fail_with_message(&RsBundle::message(
                "build.event.message.cargo.project.update.failed.no.rust.toolchain",
                &[],
            ));
            return self.cargo_projects.clone();
        };

        let projects_with_stdlib = self
            .cargo_projects
            .iter()
            .map(|cargo_project| {
                if !self.needs_sync(cargo_project) {
                    return CargoProjectWithStdlib {
                        cargo_project: cargo_project.clone(),
                        stdlib: None,
                    };
                }
                run_with_child_progress(
                    sync_progress,
                    &RsBundle::message(
                        "build.event.title.sync.project",
                        &[&cargo_project.presentable_name()],
                    ),
                    |it| it,
                    |child_progress| {
                        self.sync_project(
                            cargo_project,
                            &toolchain,
                            indicator,
                            sync_progress,
                            child_progress,
                        )
                    },
                    |progress, _| progress.finish(),
                )
            })
            .collect();
        deduplicate_projects(choose_and_attach_stdlib(projects_with_stdlib))
    }

    fn sync_project(
        &self,
        cargo_project: &Arc<CargoProject>,
        toolchain: &Arc<dyn RsToolchainBase>,
        indicator: &CancellationToken,
        sync_progress: &SyncProgress,
        child_progress: SyncProgress,
    ) -> CargoProjectWithStdlib {
        let working_directory = cargo_project.working_directory();
        if !working_directory.exists() {
            child_progress.message(
                &RsBundle::message("tooltip.project.directory.does.not.exist", &[]),
                &RsBundle::message(
                    "build.event.message.project.directory.does.not.exist.consider.detaching.project.from.cargo.tool.window",
                    &[&working_directory.as_str(), &cargo_project.presentable_name()],
                ),
                MessageKind::Error,
            );
            let mut project = cargo_project.copy();
            project.stdlib_status = UpdateStatus::UpdateFailed(RsBundle::message(
                "tooltip.project.directory.does.not.exist",
                &[],
            ));
            return CargoProjectWithStdlib {
                cargo_project: Arc::new(project),
                stdlib: None,
            };
        }

        let mut sync_warnings = Vec::new();
        let toolchain = match project_toolchain(toolchain, working_directory) {
            ProjectToolchain::Configured => toolchain.clone(),
            ProjectToolchain::Pinned(pinned) => {
                tracing::info!(
                    "`{}` is synced with the pinned toolchain at `{}`",
                    cargo_project.presentable_name(),
                    pinned.location()
                );
                pinned
            }
            ProjectToolchain::Default {
                file,
                name,
                toolchain,
            } => {
                let message = format!(
                    "Toolchain `{}` pinned by `{}` is not installed, using the default toolchain `{name}` instead. Install it with `rustup toolchain install`.",
                    file.presentable_toolchain(),
                    file.file,
                );
                child_progress.message(
                    &RsBundle::message("build.event.title.pinned.toolchain.not.installed", &[]),
                    &message,
                    MessageKind::Warning,
                );
                sync_warnings.push(message);
                toolchain
            }
            ProjectToolchain::Missing(file) => {
                let message = RsBundle::message(
                    "build.event.message.pinned.toolchain.not.installed",
                    &[
                        &file.presentable_toolchain(),
                        &file.file.as_str(),
                        &toolchain.location().as_str(),
                    ],
                );
                child_progress.message(
                    &RsBundle::message("build.event.title.pinned.toolchain.not.installed", &[]),
                    &message,
                    MessageKind::Warning,
                );
                sync_warnings.push(message.replace('\n', " "));
                toolchain.clone()
            }
        };
        let context = SyncContext {
            service: self.service.clone(),
            old_cargo_project: cargo_project.clone(),
            toolchain,
            progress: indicator.clone(),
            build_id: sync_progress.id(),
            sync_progress: child_progress,
        };
        let rustc_info_result = fetch_rustc_info(&context);
        let rustc_info = match &rustc_info_result {
            TaskResult::Ok(rustc_info) => Some(rustc_info.clone()),
            TaskResult::Err { .. } => None,
        };
        let project = cargo_project.with_rustc_info(rustc_info_result);
        let mut project = match fetch_cargo_workspace(&context, rustc_info.as_ref()) {
            TaskResult::Ok(FetchedWorkspace {
                workspace,
                failure: None,
            }) => project.with_workspace(TaskResult::Ok(workspace)),
            TaskResult::Ok(FetchedWorkspace {
                workspace,
                failure: Some((reason, message)),
            }) => project.with_workspace_members_only(workspace, reason, Some(message)),
            TaskResult::Err { reason, message } => {
                project.with_workspace(TaskResult::Err { reason, message })
            }
        };
        project.sync_warnings = sync_warnings;
        project.proc_macro_expander_path = self
            .service
            .find_proc_macro_expander_path(rustc_info.as_ref());
        let stdlib = fetch_stdlib(&context, &project, rustc_info.as_ref());
        CargoProjectWithStdlib {
            cargo_project: Arc::new(project),
            stdlib: Some(stdlib),
        }
    }
}

impl RsTask for CargoSyncTask {
    fn title(&self) -> String {
        RsBundle::message("progress.title.reloading.cargo.projects", &[])
    }

    fn task_type(&self) -> TaskType {
        TaskType::CargoSync
    }

    fn run_sync_in_unit_tests(&self) -> bool {
        true
    }

    fn run(&mut self, indicator: &CancellationToken) {
        tracing::info!("CargoSyncTask started");
        let start = Instant::now();

        let sink = self.service.sync_event_sink();
        let sync_progress =
            SyncProgress::start(sink, &RsBundle::message("build.event.title.cargo", &[]));
        let outcome =
            panic::catch_unwind(AssertUnwindSafe(|| self.do_run(indicator, &sync_progress)));
        match outcome {
            Ok(refreshed_projects) => {
                let is_update_failed = refreshed_projects
                    .iter()
                    .any(|it| matches!(it.merged_status(), UpdateStatus::UpdateFailed(_)));
                if is_update_failed {
                    sync_progress.fail();
                } else {
                    sync_progress.finish();
                }
                self.result.complete(refreshed_projects);
            }
            Err(payload) => {
                let is_cancelled = Cancelled::is_cancelled_payload(payload.as_ref());
                if is_cancelled {
                    sync_progress.cancel();
                } else {
                    sync_progress.fail();
                }
                self.result
                    .complete_exceptionally(future_error(is_cancelled, payload.as_ref()));
                panic::resume_unwind(payload);
            }
        }

        tracing::debug!(
            "Finished Cargo sync task in {} ms",
            start.elapsed().as_millis()
        );
    }
}

impl Drop for CargoSyncTask {
    /// Completes the result if the task was dropped without running, e.g. by a disposed queue.
    fn drop(&mut self) {
        self.result.complete_exceptionally(FutureError::Cancelled);
    }
}

fn future_error(is_cancelled: bool, payload: &(dyn Any + Send)) -> FutureError {
    if is_cancelled {
        return FutureError::Cancelled;
    }
    let message = payload
        .downcast_ref::<&str>()
        .map(|it| it.to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "Cargo sync failed".to_owned());
    FutureError::failed(anyhow::anyhow!(message))
}

/// The state of a project sync passed to the sync steps.
#[derive(Clone)]
pub struct SyncContext {
    pub service: Arc<CargoProjectsServiceImpl>,
    pub old_cargo_project: Arc<CargoProject>,
    pub toolchain: Arc<dyn RsToolchainBase>,
    pub progress: CancellationToken,
    pub build_id: SyncProgressId,
    pub sync_progress: SyncProgress,
}

impl SyncContext {
    pub fn id(&self) -> SyncProgressId {
        self.sync_progress.id()
    }

    pub fn run_with_child_progress<T>(
        &self,
        title: &str,
        action: impl FnOnce(&SyncContext) -> TaskResult<T>,
    ) -> TaskResult<T> {
        check_canceled(&self.progress);
        self.set_indicator_text(title);

        run_with_child_progress(
            &self.sync_progress,
            title,
            |child_progress| SyncContext {
                sync_progress: child_progress,
                ..self.clone()
            },
            |context| action(&context),
            |child_progress, result| match result {
                TaskResult::Ok(_) => child_progress.finish(),
                TaskResult::Err { reason, message } => {
                    child_progress.message(
                        reason,
                        message.as_deref().unwrap_or(""),
                        MessageKind::Error,
                    );
                    child_progress.fail();
                }
            },
        )
    }

    pub fn with_progress_text(&self, text: &str) {
        self.set_indicator_text(text);
        self.sync_progress.progress(text);
    }

    pub fn error(&self, title: &str, message: &str) {
        self.sync_progress
            .message(title, message, MessageKind::Error);
    }

    pub fn warning(&self, title: &str, message: &str) {
        self.sync_progress
            .message(title, message, MessageKind::Warning);
    }

    fn set_indicator_text(&self, text: &str) {
        (self.service.sync_event_sink())(&SyncEvent::IndicatorText {
            text: text.to_owned(),
        });
    }
}

/// Runs `action` in a new child progress of `parent`, failing or cancelling `parent` if the
/// action unwinds.
fn run_with_child_progress<T, R>(
    parent: &SyncProgress,
    title: &str,
    create_context: impl FnOnce(SyncProgress) -> T,
    action: impl FnOnce(T) -> R,
    on_result: impl FnOnce(&SyncProgress, &R),
) -> R {
    let child_progress = parent.start_child_progress(title);
    let outcome = panic::catch_unwind(AssertUnwindSafe(|| {
        let context = create_context(child_progress.clone());
        let result = action(context);
        on_result(&child_progress, &result);
        result
    }));
    match outcome {
        Ok(result) => result,
        Err(payload) => {
            if Cancelled::is_cancelled_payload(payload.as_ref()) {
                parent.cancel();
            } else {
                parent.fail();
            }
            panic::resume_unwind(payload)
        }
    }
}

fn fetch_rustc_info(context: &SyncContext) -> TaskResult<RustcInfo> {
    context.run_with_child_progress(
        &RsBundle::message("progress.text.getting.toolchain.version", &[]),
        |child_context| {
            let toolchain = &child_context.toolchain;
            if !toolchain.looks_like_valid_toolchain() {
                return TaskResult::err(
                    RsBundle::message(
                        "invalid.rust.toolchain.02",
                        &[&toolchain.presentable_location()],
                    ),
                    None,
                );
            }

            let working_directory = child_context.old_cargo_project.working_directory();
            let rustc = toolchain.rustc();

            let listener = RustcVersionProcessAdapter {
                context: child_context.clone(),
            };
            let rustc_version = match rustc.query_version_with_listener(
                working_directory,
                &child_context.progress,
                &listener,
            ) {
                Ok(version) => version,
                Err(error) => {
                    tracing::warn!("Failed to fetch rustc version: {error}");
                    context.error(
                        &RsBundle::message("build.event.title.failed.to.fetch.rustc.version", &[]),
                        &error.to_string(),
                    );
                    None
                }
            };
            let sysroot = cached(
                rustc_version.as_ref(),
                || true,
                || rustc.get_sysroot(working_directory),
            );
            let Some(sysroot) = sysroot else {
                return TaskResult::err(
                    RsBundle::message("failed.to.get.project.sysroot", &[]),
                    None,
                );
            };
            let rustup_active_toolchain = cached(
                rustc_version.as_ref(),
                || true,
                || {
                    toolchain
                        .rustup(working_directory)
                        .and_then(|it| it.active_toolchain_name())
                },
            );
            let rustc_targets = cached(
                rustc_version.as_ref(),
                || true,
                || rustc.get_targets(Some(working_directory)),
            );

            TaskResult::Ok(RustcInfo {
                sysroot,
                real_version: rustc_version.clone(),
                version: rustc_version,
                rustup_active_toolchain,
                targets: rustc_targets,
            })
        },
    )
}

/// Runs `computation` through the [`UnitTestRustcCacheService`].
fn cached<T: Clone + Send + Sync + 'static>(
    rustc_version: Option<&RustcVersion>,
    cache_if: impl FnOnce() -> bool,
    computation: impl FnOnce() -> T,
) -> T {
    (*<dyn UnitTestRustcCacheService>::cached(rustc_version, cache_if, computation)).clone()
}

struct CargoProjectWithStdlib {
    cargo_project: Arc<CargoProject>,
    stdlib: Option<TaskResult<Arc<StandardLibrary>>>,
}

struct CargoProjectWithExistingStdlib {
    rustc_version: RustcVersion,
    stdlib: Arc<StandardLibrary>,
}

/// Only one stdlib is supported at a time. If different Cargo projects have different standard
/// libraries, the most recent of them is used for all projects. A Cargo project may have a
/// different stdlib if there is a `rust-toolchain.toml` file, or if it uses `rustup override`.
fn choose_and_attach_stdlib(projects: Vec<CargoProjectWithStdlib>) -> Vec<Arc<CargoProject>> {
    let projects_with_stdlib: Vec<CargoProjectWithExistingStdlib> = projects
        .iter()
        .filter_map(|it| {
            let rustc_version = it.cargo_project.rustc_info()?.version.clone()?;
            let Some(TaskResult::Ok(stdlib)) = &it.stdlib else {
                return None;
            };
            Some(CargoProjectWithExistingStdlib {
                rustc_version,
                stdlib: stdlib.clone(),
            })
        })
        .collect();
    let embedded_stdlib = projects_with_stdlib
        .iter()
        .find(|it| it.stdlib.is_part_of_cargo_project);
    // On ties, the first project wins.
    let the_most_recent_stdlib = embedded_stdlib.or_else(|| {
        projects_with_stdlib
            .iter()
            .rev()
            .max_by(|a, b| a.rustc_version.semver.cmp(&b.rustc_version.semver))
    });
    projects
        .into_iter()
        .map(|it| match it.stdlib {
            None => it.cargo_project,
            Some(stdlib @ TaskResult::Err { .. }) => Arc::new(it.cargo_project.with_stdlib(stdlib)),
            Some(stdlib) => {
                let stdlib = match the_most_recent_stdlib {
                    Some(most_recent) => TaskResult::Ok(most_recent.stdlib.clone()),
                    None => stdlib,
                };
                Arc::new(it.cargo_project.with_stdlib(stdlib))
            }
        })
        .collect()
}

/// There are 2 kinds of possible Cargo project duplication:
///
/// 1. Direct duplication: when there are 2 projects with the same manifest.
/// 2. Duplication of workspace members: when there is a project with a Cargo workspace
///    consisting of several packages and one of them is also added as a separate Cargo project.
///    A user can do this by first attaching 2 independent projects and then making one of them
///    a workspace member of the other one.
///
/// Keep in sync with `is_existing_project`.
fn deduplicate_projects(projects: Vec<Arc<CargoProject>>) -> Vec<Arc<CargoProject>> {
    let mut seen_manifests = FxHashSet::default();
    let projects: Vec<Arc<CargoProject>> = projects
        .into_iter()
        .filter(|it| seen_manifests.insert(it.manifest().to_owned()))
        .collect();

    let project_root_to_workspace_packages: FxHashMap<&Utf8Path, FxHashSet<Utf8PathBuf>> = projects
        .iter()
        .map(|project| {
            let package_roots = project
                .raw_workspace()
                .into_iter()
                .flat_map(CargoWorkspace::packages)
                .filter(|pkg| pkg.origin() == PackageOrigin::Workspace)
                .map(|pkg| pkg.root_directory())
                .collect();
            (project.working_directory(), package_roots)
        })
        .collect();

    // Consider this setup:
    // ```
    // +-- root-project // <- attached as cargo project
    // |   +-- Cargo.toml // workspace.members = ["subpackage"]
    // |   +-- subpackage // <- attached as cargo project (should be removed)
    // |       +-- Cargo.toml
    // ```
    // In this case, we want to remove `subpackage` project and leave only `root-project`, but
    // ONLY if `subpackage` is a workspace member of `root-project`. Cargo requires a workspace
    // root to be an ancestor of its members, so the ancestors of each project root are checked
    // for a project including this one as a workspace package.
    let is_member_of_ancestor = |project: &CargoProject| {
        let project_root_path = project.working_directory();
        project_root_path.ancestors().skip(1).any(|ancestor_path| {
            project_root_to_workspace_packages
                .get(ancestor_path)
                .is_some_and(|roots| roots.contains(project_root_path))
        })
    };
    let projects_to_remove: Vec<bool> = projects
        .iter()
        .map(|it| is_member_of_ancestor(it))
        .collect();

    projects
        .iter()
        .zip(projects_to_remove)
        .filter(|(_, remove)| !remove)
        .map(|(project, _)| project.clone())
        .collect()
}

/// The workspace of a project, which only has the workspace members when `cargo metadata`
/// failed with `failure`, its reason and message.
struct FetchedWorkspace {
    workspace: CargoWorkspace,
    failure: Option<(String, String)>,
}

fn fetch_cargo_workspace(
    context: &SyncContext,
    rustc_info: Option<&RustcInfo>,
) -> TaskResult<FetchedWorkspace> {
    context.run_with_child_progress(
        &RsBundle::message("progress.text.updating.workspace.info", &[]),
        |child_context| {
            let toolchain = &child_context.toolchain;
            if !toolchain.looks_like_valid_toolchain() {
                return TaskResult::err(
                    RsBundle::message(
                        "invalid.rust.toolchain.0",
                        &[&toolchain.presentable_location()],
                    ),
                    None,
                );
            }
            let rustc_version = rustc_info.and_then(|it| it.version.as_ref());
            let project_directory = child_context.old_cargo_project.working_directory();
            let cargo = toolchain.cargo_or_wrapper(Some(project_directory));
            let has_local_cargo_dir = || project_directory.join(".cargo").exists();

            let cargo_config_result = <dyn UnitTestRustcCacheService>::cached(
                rustc_version,
                || !has_local_cargo_dir(),
                || cargo.get_config(&child_context.progress, project_directory),
            );
            let cargo_config = match &*cargo_config_result {
                Ok(config) => config.clone(),
                Err(error) => {
                    let message = RsBundle::message(
                        "build.event.message.fetching.cargo.config.failed",
                        &[&error.to_string()],
                    );
                    child_context.warning(
                        &RsBundle::message("build.event.title.fetching.cargo.config", &[]),
                        &message,
                    );
                    CargoConfig::default()
                }
            };

            child_context
                .service
                .cargo_event_service()
                .on_metadata_call(project_directory);
            let build_targets = if cargo_config.build_targets.is_empty() {
                rustc_version.map(|it| it.host.clone()).into_iter().collect()
            } else {
                cargo_config.build_targets.clone()
            };
            let build_targets = NormalizedBuildTargets::new(&build_targets);
            let listener_provider = |call_type: CargoCallType| -> Option<Box<dyn ProcessListener>> {
                match call_type {
                    CargoCallType::Metadata => Some(Box::new(SyncProcessAdapter {
                        context: child_context.clone(),
                    })),
                    CargoCallType::BuildScriptCheck => {
                        let child_progress = child_context.sync_progress.start_child_progress(
                            &RsBundle::message("build.event.title.build.scripts.evaluation", &[]),
                        );
                        Some(Box::new(SyncCargoBuildAdapter {
                            context: SyncContext {
                                sync_progress: child_progress,
                                ..child_context.clone()
                            },
                        }))
                    }
                }
            };
            let feature_activation = child_context.service.rust_settings().feature_activation();
            let build_scripts_options = BuildScriptsOptions {
                feature_activation,
                rustc_version_is_current: true,
            };
            let description = cargo.full_project_description_with(
                child_context.service.as_ref(),
                &child_context.progress,
                project_directory,
                build_targets.as_slice(),
                rustc_version,
                build_scripts_options,
                &listener_provider,
            );
            let (workspace_data, failure) = match description {
                Ok(description) => {
                    if description.status == ProjectDescriptionStatus::BuildScriptEvaluationError
                    {
                        let mut message = RsBundle::message(
                            "build.event.message.build.scripts.evaluation.failed.features.based.on.generated.info.by.build.scripts.may.not.work.in.your.ide",
                            &[],
                        );
                        for failure in &description.build_script_failures {
                            message.push_str("\n\n");
                            message.push_str(failure);
                        }
                        child_context.warning(
                            &RsBundle::message(
                                "build.event.title.build.scripts.evaluation.failed",
                                &[],
                            ),
                            &message,
                        );
                    }
                    (description.workspace_data, None)
                }
                // Like rust-analyzer, the workspace members are still analyzed with the
                // standard library when Cargo fails to resolve the dependencies, unless the
                // workspace of the last successful sync is there to keep.
                Err(error) => {
                    let reason = RsBundle::message("failed.to.run.cargo", &[]);
                    let message = error.to_string();
                    let old_project = &child_context.old_cargo_project;
                    if old_project.raw_workspace().is_some()
                        && *old_project.workspace_status() == UpdateStatus::UpToDate
                    {
                        return TaskResult::err(reason, Some(message));
                    }
                    let Ok(members) = cargo.workspace_members_description(
                        child_context.service.as_ref(),
                        &child_context.progress,
                        project_directory,
                        build_targets.as_slice(),
                    ) else {
                        return TaskResult::err(reason, Some(message));
                    };
                    child_context.error(&reason, &message);
                    (members, Some((reason, message)))
                }
            };

            let manifest_path = project_directory.join(CargoConstants::MANIFEST_FILE);

            let cfg_options_result = <dyn UnitTestRustcCacheService>::cached(
                rustc_version,
                || !has_local_cargo_dir(),
                || cargo.get_cfg_option(&child_context.progress, Some(project_directory)),
            );
            let cfg_options = match &*cfg_options_result {
                Ok(cfg_options) => cfg_options.clone(),
                // `cargo rustc` fails in virtual workspaces and packages with several targets,
                // so `rustc` is asked directly, with the build target and the flags of the
                // Cargo config.
                Err(error) => {
                    let target = cargo_config.build_targets.first().map(String::as_str);
                    let rustflags = cfg_affecting_rustflags(
                        &cargo_config.rustflags(target.or(rustc_version.map(|it| it.host.as_str()))),
                    );
                    match toolchain.rustc().get_cfg_options_for_target(
                        target,
                        &rustflags,
                        Some(project_directory),
                    ) {
                        Some(options) => options,
                        None => {
                            let message = RsBundle::message(
                                "build.event.message.fetching.target.specific.cfg.options.failed.fallback.to.host.options",
                                &[&error.to_string()],
                            );
                            child_context.warning(
                                &RsBundle::message(
                                    "build.event.title.fetching.target.specific.cfg.options",
                                    &[],
                                ),
                                &message,
                            );
                            toolchain.rustc().get_cfg_options(Some(project_directory))
                        }
                    }
                }
            };

            let workspace =
                CargoWorkspace::deserialize(manifest_path, &workspace_data, cfg_options, cargo_config)
                    .with_feature_activation(feature_activation);
            TaskResult::Ok(FetchedWorkspace { workspace, failure })
        },
    )
}

fn fetch_stdlib(
    context: &SyncContext,
    cargo_project: &CargoProject,
    rustc_info: Option<&RustcInfo>,
) -> TaskResult<Arc<StandardLibrary>> {
    context.run_with_child_progress(
        &RsBundle::message("progress.text.getting.rust.stdlib", &[]),
        |child_context| {
            let toolchain = &child_context.toolchain;
            let rustc_version = rustc_info.and_then(|it| it.version.as_ref());
            let rustup_active_toolchain =
                rustc_info.and_then(|it| it.rustup_active_toolchain.as_deref());
            let cargo = toolchain.cargo();
            let stdlib_cargo = StdlibCargoInProject {
                cargo: &cargo,
                context: child_context.service.as_ref(),
                owner: &child_context.progress,
            };
            let working_directory = cargo_project.working_directory();

            if cargo_project.does_project_looks_like_rustc() {
                // rust-lang/rust contains stdlib inside the project
                let std = StandardLibrary::from_path(
                    Some(&stdlib_cargo),
                    working_directory,
                    rustc_version,
                    rustup_active_toolchain,
                    &CargoConfig::default(),
                    true,
                );
                if let Some(std) = std {
                    return TaskResult::Ok(Arc::new(std));
                }
            }

            let cargo_config = cargo_project
                .raw_workspace()
                .map(|it| it.cargo_config().clone())
                .unwrap_or_default();
            let Some(rustup) = toolchain.rustup(working_directory) else {
                let explicit_path = child_context
                    .service
                    .rust_settings()
                    .explicit_path_to_stdlib()
                    .map(Utf8PathBuf::from)
                    .or_else(|| toolchain.rustc().get_stdlib_from_sysroot(working_directory));
                let Some(explicit_path) = explicit_path else {
                    return TaskResult::err(
                        RsBundle::message("no.explicit.stdlib.or.rustup.found", &[]),
                        None,
                    );
                };
                let lib = StandardLibrary::from_path(
                    Some(&stdlib_cargo),
                    &explicit_path,
                    rustc_version,
                    rustup_active_toolchain,
                    &cargo_config,
                    false,
                );
                return match lib {
                    None => TaskResult::err(
                        RsBundle::message("invalid.standard.library.0", &[&explicit_path.as_str()]),
                        None,
                    ),
                    Some(lib) => TaskResult::Ok(Arc::new(lib)),
                };
            };

            fetch_stdlib_with_rustup(&rustup, &stdlib_cargo, rustc_info, &cargo_config)
        },
    )
}

fn fetch_stdlib_with_rustup(
    rustup: &Rustup,
    stdlib_cargo: &StdlibCargoInProject<'_>,
    rustc_info: Option<&RustcInfo>,
    cargo_config: &CargoConfig,
) -> TaskResult<Arc<StandardLibrary>> {
    let rustc_version = rustc_info.and_then(|it| it.version.as_ref());
    // `rust-src` is installed if its sources are in the sysroot that `rustc` reported
    let installed = rustc_info
        .map(|it| Utf8PathBuf::from(&it.sysroot).join("lib/rustlib/src/rust"))
        .filter(|it| it.exists());
    let download = match installed {
        Some(sources) => DownloadResult::Ok(sources),
        None => cached(
            rustc_version,
            || true,
            || rustup.download_stdlib(None, None),
        ),
    };
    match download {
        DownloadResult::Ok(sources) => {
            let lib = StandardLibrary::from_path(
                Some(stdlib_cargo),
                &sources,
                rustc_version,
                rustc_info.and_then(|it| it.rustup_active_toolchain.as_deref()),
                cargo_config,
                false,
            );
            match lib {
                None => TaskResult::err(
                    RsBundle::message("corrupted.standard.library.0", &[&sources.as_str()]),
                    None,
                ),
                Some(lib) => TaskResult::Ok(Arc::new(lib)),
            }
        }
        DownloadResult::Err(error) => {
            TaskResult::err(RsBundle::message("download.failed.0", &[&error]), None)
        }
    }
}

struct SyncProcessAdapter {
    context: SyncContext,
}

impl ProcessListener for SyncProcessAdapter {
    fn on_text_available(&self, text: &str, _output_type: ProcessOutputType) {
        let text = text.trim();
        if text.starts_with("Updating") || text.starts_with("Downloading") {
            self.context.with_progress_text(text);
        }
        if text.starts_with("Vendoring") {
            // The vendoring message has the format
            // "Vendoring %package_name% v%package_version% (%src_dir%) to %dst_dir%",
            // so only "Vendoring %package_name% v%package_version%" is shown
            let progress_text = text.find(" (").map_or(text, |index| &text[..index]);
            self.context.with_progress_text(progress_text);
        }
    }
}

impl ProcessProgressListener for SyncProcessAdapter {
    fn error(&self, title: &str, message: &str) {
        self.context.error(title, message);
    }

    fn warning(&self, title: &str, message: &str) {
        self.context.warning(title, message);
    }
}

struct RustcVersionProcessAdapter {
    context: SyncContext,
}

impl ProcessListener for RustcVersionProcessAdapter {
    fn on_text_available(&self, text: &str, _output_type: ProcessOutputType) {
        let text = text.trim();
        if text.starts_with("info:") {
            let prefix = RsBundle::message("progress.text.info", &[]);
            let text = text.strip_prefix(prefix.as_str()).unwrap_or(text).trim();
            self.context.with_progress_text(text);
        }
    }
}

/// Reports the output of the build script evaluation to its own sync progress node.
struct SyncCargoBuildAdapter {
    context: SyncContext,
}

impl ProcessListener for SyncCargoBuildAdapter {
    fn on_text_available(&self, text: &str, output_type: ProcessOutputType) {
        self.context.sync_progress.output(text, output_type);
    }

    fn process_terminated(&self, exit_code: i32) {
        let progress = &self.context.sync_progress;
        if exit_code == 0 {
            progress.finish();
        } else if self.context.progress.is_cancelled() {
            progress.cancel();
        } else {
            progress.fail();
        }
    }
}

#[cfg(test)]
mod tests {
    use rover_base::vfs::Vfs;
    use semver::Version;

    use super::*;
    use crate::cargo::CfgOptions;
    use crate::project::workspace::cargo_workspace::tests::{lib, package};
    use crate::project::workspace::{CargoWorkspaceData, CargoWorkspaceDataPackage};
    use crate::toolchain::RustChannel;

    fn workspace_package(name: &str, root: &str) -> CargoWorkspaceDataPackage {
        CargoWorkspaceDataPackage {
            content_root_url: root.to_owned(),
            ..package(name, PackageOrigin::Workspace, vec![lib(name, name)], &[])
        }
    }

    fn project(vfs: &Arc<Vfs>, root: &str, members: &[&str]) -> Arc<CargoProject> {
        let data = CargoWorkspaceData {
            packages: members
                .iter()
                .map(|it| workspace_package(it, &format!("{root}/{it}")))
                .chain([workspace_package("root", root)])
                .collect(),
            ..CargoWorkspaceData::default()
        };
        let manifest = Utf8PathBuf::from(format!("{root}/Cargo.toml"));
        let mut project = CargoProject::new(manifest.clone(), vfs.clone());
        project.raw_workspace = Some(CargoWorkspace::deserialize(
            manifest,
            &data,
            CfgOptions::default(),
            CargoConfig::default(),
        ));
        Arc::new(project)
    }

    fn manifests(projects: &[Arc<CargoProject>]) -> Vec<&str> {
        projects.iter().map(|it| it.manifest().as_str()).collect()
    }

    #[test]
    fn attaching_reloads_only_new_and_outdated_projects() {
        let vfs = Arc::new(Vfs::new());
        let service = CargoProjectsServiceImpl::new(
            vfs.clone(),
            Arc::default(),
            Arc::default(),
            Arc::new(rover_base::notifications::RecordingNotificationSink::default()),
        );
        let up_to_date = {
            let mut project = project(&vfs, "/up-to-date", &[]).copy();
            project.workspace_status = UpdateStatus::UpToDate;
            project.stdlib_status = UpdateStatus::UpToDate;
            project.rustc_info_status = UpdateStatus::UpToDate;
            Arc::new(project)
        };
        let outdated = project(&vfs, "/outdated", &[]);
        let attached = project(&vfs, "/attached", &[]);
        let projects = vec![up_to_date.clone(), outdated.clone(), attached.clone()];

        let task = CargoSyncTask::new(
            service.clone(),
            projects.clone(),
            CargoProjectsFuture::new(),
        );
        assert!(projects.iter().all(|it| task.needs_sync(it)));

        let task = task.with_only(FxHashSet::from_iter([attached.manifest().to_owned()]));
        assert!(!task.needs_sync(&up_to_date));
        assert!(task.needs_sync(&outdated));
        assert!(task.needs_sync(&attached));
    }

    #[test]
    fn deduplication() {
        let vfs = Arc::new(Vfs::new());
        let projects = vec![
            project(&vfs, "/ws/sub", &[]),
            project(&vfs, "/ws", &["sub"]),
            project(&vfs, "/ws", &[]),
            project(&vfs, "/ws/other", &[]),
            project(&vfs, "/independent", &[]),
        ];
        assert_eq!(
            manifests(&deduplicate_projects(projects)),
            [
                "/ws/Cargo.toml",
                "/ws/other/Cargo.toml",
                "/independent/Cargo.toml"
            ]
        );
    }

    fn stdlib(is_part_of_cargo_project: bool) -> Arc<StandardLibrary> {
        Arc::new(StandardLibrary {
            workspace_data: CargoWorkspaceData::default(),
            is_hardcoded: true,
            is_part_of_cargo_project,
        })
    }

    fn with_version(vfs: &Arc<Vfs>, root: &str, version: Option<&str>) -> Arc<CargoProject> {
        let mut project =
            CargoProject::new(Utf8PathBuf::from(format!("{root}/Cargo.toml")), vfs.clone());
        project.rustc_info = Some(RustcInfo::new(
            "",
            version.map(|it| {
                RustcVersion::new(Version::parse(it).unwrap(), "x86_64", RustChannel::Stable)
            }),
        ));
        Arc::new(project)
    }

    #[test]
    fn the_most_recent_stdlib_is_attached() {
        let vfs = Arc::new(Vfs::new());
        let old = stdlib(false);
        let new = stdlib(false);
        let other_new = stdlib(false);
        let projects = vec![
            CargoProjectWithStdlib {
                cargo_project: with_version(&vfs, "/a", Some("1.60.0")),
                stdlib: Some(TaskResult::Ok(old.clone())),
            },
            CargoProjectWithStdlib {
                cargo_project: with_version(&vfs, "/b", Some("1.70.0")),
                stdlib: Some(TaskResult::Ok(new.clone())),
            },
            CargoProjectWithStdlib {
                cargo_project: with_version(&vfs, "/c", Some("1.70.0")),
                stdlib: Some(TaskResult::Ok(other_new)),
            },
            CargoProjectWithStdlib {
                cargo_project: with_version(&vfs, "/d", None),
                stdlib: Some(TaskResult::err("failed", None)),
            },
            CargoProjectWithStdlib {
                cargo_project: with_version(&vfs, "/e", None),
                stdlib: None,
            },
        ];
        let result = choose_and_attach_stdlib(projects);
        for project in &result[..3] {
            assert!(Arc::ptr_eq(project.stdlib.as_ref().unwrap(), &new));
            assert_eq!(project.stdlib_status, UpdateStatus::UpToDate);
        }
        assert!(result[3].stdlib.is_none());
        assert_eq!(
            result[3].stdlib_status,
            UpdateStatus::UpdateFailed("failed".to_owned())
        );
        assert_eq!(result[4].stdlib_status, UpdateStatus::NeedsUpdate);
    }

    #[test]
    fn embedded_stdlib_wins() {
        let vfs = Arc::new(Vfs::new());
        let embedded = stdlib(true);
        let projects = vec![
            CargoProjectWithStdlib {
                cargo_project: with_version(&vfs, "/a", Some("1.80.0")),
                stdlib: Some(TaskResult::Ok(stdlib(false))),
            },
            CargoProjectWithStdlib {
                cargo_project: with_version(&vfs, "/rust", Some("1.60.0")),
                stdlib: Some(TaskResult::Ok(embedded.clone())),
            },
        ];
        for project in choose_and_attach_stdlib(projects) {
            assert!(Arc::ptr_eq(project.stdlib.as_ref().unwrap(), &embedded));
        }
    }

    #[test]
    fn sync_progress_events() {
        let events = Arc::new(parking_lot::Mutex::new(Vec::new()));
        let sink: SyncEventSink = Arc::new({
            let events = events.clone();
            move |event: &SyncEvent| events.lock().push(event.clone())
        });
        let root = SyncProgress::start(sink, "Cargo");
        let result = run_with_child_progress(
            &root,
            "child",
            |it| it,
            |child| {
                child.message("title", "message", MessageKind::Warning);
                42
            },
            |progress, _| progress.finish(),
        );
        assert_eq!(result, 42);

        let cancelled = panic::catch_unwind(AssertUnwindSafe(|| {
            run_with_child_progress(
                &root,
                "cancelled",
                |it| it,
                |_| -> () { Cancelled::throw() },
                |_, _| {},
            )
        }));
        assert!(cancelled.is_err());

        let events = events.lock();
        let root_id = root.id();
        assert!(
            matches!(&events[0], SyncEvent::Started { id, parent_id: None, title } if *id == root_id && title == "Cargo")
        );
        let SyncEvent::Started {
            id: child_id,
            parent_id: Some(parent),
            ..
        } = &events[1]
        else {
            panic!("unexpected event {:?}", events[1]);
        };
        assert_eq!(*parent, root_id);
        assert!(
            matches!(&events[2], SyncEvent::Message { id, kind: MessageKind::Warning, .. } if id == child_id)
        );
        assert_eq!(
            events[3],
            SyncEvent::Finished {
                id: *child_id,
                result: SyncResult::Success
            }
        );
        assert!(matches!(&events[4], SyncEvent::Started { .. }));
        assert_eq!(
            events[5],
            SyncEvent::Finished {
                id: root_id,
                result: SyncResult::Cancelled
            }
        );
    }
}
