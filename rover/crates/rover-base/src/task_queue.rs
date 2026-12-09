//! Ported from intellij-rust: src/main/kotlin/org/rust/util/RsBackgroundTaskQueue.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/RsProjectTaskQueueService.kt

use std::any::Any;
use std::collections::VecDeque;
use std::fmt;
use std::panic::{self, AssertUnwindSafe};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use parking_lot::{Condvar, Mutex};

use crate::cancel::{CancellationSource, CancellationToken, Cancelled, with_cancellation_token};
use crate::openapiext::is_unit_test_mode;

/// Higher position in the enum means higher priority. Newly submitted tasks with higher or
/// equal priority cancel other tasks with lower or equal priority if those can be cancelled by
/// others. E.g. [`TaskType::CargoSync`] cancels [`TaskType::MacrosUnprocessed`] and subsequent
/// but not [`TaskType::MacrosClear`] or itself; [`TaskType::MacrosUnprocessed`] cancels itself,
/// [`TaskType::MacrosFull`] and subsequent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TaskType {
    CargoSync,
    MacrosClear,
    MacrosUnprocessed,
    MacrosFull,
    /// Can't be cancelled, cancels nothing. Must stay the last variant.
    Independent,
}

impl TaskType {
    pub const fn can_be_canceled_by_other(self) -> bool {
        match self {
            TaskType::CargoSync | TaskType::MacrosClear | TaskType::Independent => false,
            TaskType::MacrosUnprocessed | TaskType::MacrosFull => true,
        }
    }

    pub fn can_cancel_other(self, other: TaskType) -> bool {
        other.can_be_canceled_by_other() && self <= other
    }
}

/// A background task, the equivalent of IntelliJ's `Task.Backgroundable` together with the
/// `RsTask` extensions.
pub trait RsTask: Send {
    fn title(&self) -> String;

    fn task_type(&self) -> TaskType {
        TaskType::Independent
    }

    /// The delay in milliseconds before a client should show progress for this task.
    fn progress_bar_show_delay(&self) -> u32 {
        0
    }

    /// If true, the task does not start until the project leaves dumb mode.
    fn wait_for_smart_mode(&self) -> bool {
        false
    }

    fn run_sync_in_unit_tests(&self) -> bool {
        false
    }

    /// Runs the task. `indicator` is also installed as the current cancellation token, so
    /// `check_canceled_current` observes it.
    fn run(&mut self, indicator: &CancellationToken);

    fn on_success(&mut self) {}

    fn on_cancel(&mut self) {}

    fn on_throwable(&mut self, error: &str) {
        tracing::error!("Background task `{}` failed: {error}", self.title());
    }

    fn on_finished(&mut self) {}
}

/// Tells whether indices are being built, the equivalent of IntelliJ's `DumbService`.
pub trait DumbService: Send + Sync {
    fn is_dumb(&self) -> bool;

    /// Blocks until smart mode or until `token` is cancelled.
    fn wait_for_smart_mode(&self, token: &CancellationToken);
}

struct TaskData {
    title: String,
    task_type: TaskType,
    task: Mutex<Option<Box<dyn RsTask>>>,
    source: CancellationSource,
}

impl TaskData {
    fn cancel(&self) {
        self.source.cancel();
    }
}

#[derive(Default)]
struct QueueState {
    pending: VecDeque<Arc<TaskData>>,
    /// Submitted tasks that are not finished yet.
    cancelable_tasks: Vec<Arc<TaskData>>,
    is_processing: bool,
    is_disposed: bool,
    worker_started: bool,
}

impl QueueState {
    fn cancel_tasks(&mut self, task_type: TaskType) {
        self.cancelable_tasks.retain(|data| {
            if task_type.can_cancel_other(data.task_type) {
                data.cancel();
                false
            } else {
                true
            }
        });
    }
}

struct Shared {
    state: Mutex<QueueState>,
    work_available: Condvar,
    became_empty: Condvar,
    dumb_service: Option<Arc<dyn DumbService>>,
}

/// Runs background tasks sequentially on a dedicated worker thread. Inspired by IntelliJ's
/// `BackgroundTaskQueue`.
pub struct RsBackgroundTaskQueue {
    shared: Arc<Shared>,
}

impl Default for RsBackgroundTaskQueue {
    fn default() -> RsBackgroundTaskQueue {
        RsBackgroundTaskQueue::new(None)
    }
}

impl fmt::Debug for RsBackgroundTaskQueue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RsBackgroundTaskQueue")
            .field("is_empty", &self.is_empty())
            .finish()
    }
}

impl RsBackgroundTaskQueue {
    /// Creates a queue; tasks waiting for smart mode consult `dumb_service`, and run right away
    /// without one.
    pub fn new(dumb_service: Option<Arc<dyn DumbService>>) -> RsBackgroundTaskQueue {
        RsBackgroundTaskQueue {
            shared: Arc::new(Shared {
                state: Mutex::new(QueueState::default()),
                work_available: Condvar::new(),
                became_empty: Condvar::new(),
                dumb_service,
            }),
        }
    }

    /// Whether there are no running or pending tasks.
    pub fn is_empty(&self) -> bool {
        let state = self.shared.state.lock();
        state.pending.is_empty() && !state.is_processing
    }

    pub fn run(&self, mut task: Box<dyn RsTask>) {
        if is_unit_test_mode() && task.run_sync_in_unit_tests() {
            execute_task(task.as_mut(), &CancellationToken::never());
            return;
        }
        let mut state = self.shared.state.lock();
        if state.is_disposed {
            tracing::debug!(
                "Dropping task `{}` submitted to a disposed queue",
                task.title()
            );
            return;
        }
        let title = task.title();
        tracing::debug!("Scheduling task `{title}`");
        let task_type = task.task_type();
        state.cancel_tasks(task_type);
        let data = Arc::new(TaskData {
            title,
            task_type,
            task: Mutex::new(Some(task)),
            source: CancellationSource::new(),
        });
        // Tracked even if it can't be cancelled by other tasks, because `dispose` cancels it.
        state.cancelable_tasks.push(data.clone());
        state.pending.push_back(data);
        if !state.worker_started {
            let shared = self.shared.clone();
            match thread::Builder::new()
                .name("RsBackgroundTaskQueue".to_owned())
                .spawn(move || process_queue(&shared))
            {
                Ok(_) => state.worker_started = true,
                Err(error) => tracing::error!("Failed to start the background task queue: {error}"),
            }
        }
        self.shared.work_available.notify_one();
    }

    /// Cancels the running and pending tasks that `task_type` can cancel.
    pub fn cancel_tasks(&self, task_type: TaskType) {
        self.shared.state.lock().cancel_tasks(task_type);
    }

    /// Blocks until the queue is empty, returning `false` if `timeout` elapsed first.
    pub fn wait_until_empty(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut state = self.shared.state.lock();
        while !state.pending.is_empty() || state.is_processing {
            if self
                .shared
                .became_empty
                .wait_until(&mut state, deadline)
                .timed_out()
            {
                return state.pending.is_empty() && !state.is_processing;
            }
        }
        true
    }

    /// Drops the pending tasks, cancels the running one and stops the worker thread.
    pub fn dispose(&self) {
        let mut state = self.shared.state.lock();
        state.is_disposed = true;
        state.pending.clear();
        for data in state.cancelable_tasks.drain(..) {
            data.cancel();
        }
        self.shared.work_available.notify_all();
        if !state.is_processing {
            self.shared.became_empty.notify_all();
        }
    }
}

impl Drop for RsBackgroundTaskQueue {
    fn drop(&mut self) {
        self.dispose();
    }
}

fn process_queue(shared: &Shared) {
    loop {
        let data = {
            let mut state = shared.state.lock();
            loop {
                if state.is_disposed {
                    return;
                }
                if let Some(data) = state.pending.pop_front() {
                    state.is_processing = true;
                    break data;
                }
                shared.work_available.wait(&mut state);
            }
        };
        process_task(shared, &data);
        let mut state = shared.state.lock();
        state.cancelable_tasks.retain(|it| !Arc::ptr_eq(it, &data));
        state.is_processing = false;
        if state.pending.is_empty() || state.is_disposed {
            shared.became_empty.notify_all();
        }
    }
}

fn process_task(shared: &Shared, data: &TaskData) {
    let token = data.source.token();
    if token.is_cancelled() {
        return;
    }
    let Some(mut task) = data.task.lock().take() else {
        return;
    };
    if task.wait_for_smart_mode()
        && let Some(dumb_service) = &shared.dumb_service
        && dumb_service.is_dumb()
    {
        dumb_service.wait_for_smart_mode(&token);
        if token.is_cancelled() {
            return;
        }
    }
    tracing::debug!("Running task `{}`", data.title);
    let outcome = panic::catch_unwind(AssertUnwindSafe(|| execute_task(task.as_mut(), &token)));
    if let Err(payload) = outcome {
        tracing::error!(
            "Task `{}` panicked in a callback: {}",
            data.title,
            panic_message(payload.as_ref())
        );
    }
}

/// Runs a task with its callbacks on the current thread.
fn execute_task(task: &mut dyn RsTask, indicator: &CancellationToken) {
    let result = with_cancellation_token(indicator.clone(), || {
        panic::catch_unwind(AssertUnwindSafe(|| task.run(indicator)))
    });
    match result {
        Ok(()) if indicator.is_cancelled() => task.on_cancel(),
        Ok(()) => task.on_success(),
        Err(payload) if Cancelled::is_cancelled_payload(payload.as_ref()) => task.on_cancel(),
        Err(payload) => task.on_throwable(&panic_message(payload.as_ref())),
    }
    task.on_finished();
}

fn panic_message(payload: &(dyn Any + Send)) -> String {
    if let Some(message) = payload.downcast_ref::<&str>() {
        message.to_string()
    } else if let Some(message) = payload.downcast_ref::<String>() {
        message.clone()
    } else {
        "unknown panic".to_owned()
    }
}

/// A common queue for Cargo and macro expansion tasks that should be executed sequentially.
/// Newly submitted tasks can cancel running or pending tasks, see [`TaskType`].
#[derive(Debug, Default)]
pub struct RsProjectTaskQueueService {
    queue: RsBackgroundTaskQueue,
}

impl RsProjectTaskQueueService {
    pub fn new(dumb_service: Option<Arc<dyn DumbService>>) -> RsProjectTaskQueueService {
        RsProjectTaskQueueService {
            queue: RsBackgroundTaskQueue::new(dumb_service),
        }
    }

    pub fn run(&self, task: Box<dyn RsTask>) {
        self.queue.run(task);
    }

    /// Equivalent to running an empty task of type `task_type`.
    pub fn cancel_tasks(&self, task_type: TaskType) {
        self.queue.cancel_tasks(task_type);
    }

    /// Whether there are no running or pending tasks.
    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }

    pub fn wait_until_empty(&self, timeout: Duration) -> bool {
        self.queue.wait_until_empty(timeout)
    }

    pub fn dispose(&self) {
        self.queue.dispose();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cancel::check_canceled_current;
    use crossbeam_channel::{Receiver, Sender, bounded, unbounded};

    const TIMEOUT: Duration = Duration::from_secs(10);

    type Log = Arc<Mutex<Vec<String>>>;

    struct TestTask {
        name: &'static str,
        task_type: TaskType,
        log: Log,
        started: Option<Sender<()>>,
        gate: Option<Receiver<()>>,
        block_until_cancelled: bool,
        wait_for_smart_mode: bool,
        run_sync_in_unit_tests: bool,
        fail: bool,
    }

    impl TestTask {
        fn new(name: &'static str, task_type: TaskType, log: &Log) -> TestTask {
            TestTask {
                name,
                task_type,
                log: log.clone(),
                started: None,
                gate: None,
                block_until_cancelled: false,
                wait_for_smart_mode: false,
                run_sync_in_unit_tests: false,
                fail: false,
            }
        }

        fn blocking(mut self) -> (TestTask, Receiver<()>) {
            let (sender, receiver) = bounded(1);
            self.started = Some(sender);
            self.block_until_cancelled = true;
            (self, receiver)
        }

        fn gated(mut self) -> (TestTask, Sender<()>) {
            let (sender, receiver) = bounded(1);
            self.gate = Some(receiver);
            (self, sender)
        }

        fn record(&self, event: &str) {
            self.log.lock().push(format!("{} {event}", self.name));
        }
    }

    impl RsTask for TestTask {
        fn title(&self) -> String {
            self.name.to_owned()
        }

        fn task_type(&self) -> TaskType {
            self.task_type
        }

        fn wait_for_smart_mode(&self) -> bool {
            self.wait_for_smart_mode
        }

        fn run_sync_in_unit_tests(&self) -> bool {
            self.run_sync_in_unit_tests
        }

        fn run(&mut self, indicator: &CancellationToken) {
            self.record("run");
            if let Some(started) = &self.started {
                started.send(()).unwrap();
            }
            if let Some(gate) = &self.gate {
                gate.recv_timeout(TIMEOUT).unwrap();
            }
            if self.fail {
                panic!("task failed");
            }
            while self.block_until_cancelled && !indicator.is_cancelled() {
                thread::sleep(Duration::from_millis(1));
            }
            check_canceled_current();
        }

        fn on_success(&mut self) {
            self.record("success");
        }

        fn on_cancel(&mut self) {
            self.record("cancel");
        }

        fn on_throwable(&mut self, error: &str) {
            self.record(&format!("error: {error}"));
        }
    }

    fn log() -> Log {
        Arc::new(Mutex::new(Vec::new()))
    }

    #[test]
    fn task_types() {
        use TaskType::*;
        assert!(CargoSync.can_cancel_other(MacrosUnprocessed));
        assert!(CargoSync.can_cancel_other(MacrosFull));
        assert!(!CargoSync.can_cancel_other(MacrosClear));
        assert!(!CargoSync.can_cancel_other(CargoSync));
        assert!(MacrosUnprocessed.can_cancel_other(MacrosUnprocessed));
        assert!(!MacrosFull.can_cancel_other(MacrosUnprocessed));
        assert!(!Independent.can_cancel_other(MacrosFull));
        assert!(!MacrosClear.can_cancel_other(Independent));
    }

    #[test]
    fn runs_tasks_sequentially() {
        let log = log();
        let queue = RsBackgroundTaskQueue::default();
        assert!(queue.is_empty());
        queue.run(Box::new(TestTask::new("a", TaskType::Independent, &log)));
        queue.run(Box::new(TestTask::new("b", TaskType::Independent, &log)));
        let mut failing = TestTask::new("c", TaskType::Independent, &log);
        failing.fail = true;
        queue.run(Box::new(failing));
        assert!(queue.wait_until_empty(TIMEOUT));
        assert!(queue.is_empty());
        assert_eq!(
            *log.lock(),
            [
                "a run",
                "a success",
                "b run",
                "b success",
                "c run",
                "c error: task failed"
            ]
        );
    }

    #[test]
    fn new_tasks_cancel_lower_priority_tasks() {
        let log = log();
        let queue = RsProjectTaskQueueService::default();
        let (gate, open_gate) = TestTask::new("gate", TaskType::Independent, &log).gated();
        queue.run(Box::new(gate));
        queue.run(Box::new(TestTask::new("full", TaskType::MacrosFull, &log)));
        queue.run(Box::new(TestTask::new(
            "clear",
            TaskType::MacrosClear,
            &log,
        )));
        queue.run(Box::new(TestTask::new(
            "unprocessed",
            TaskType::MacrosUnprocessed,
            &log,
        )));
        queue.run(Box::new(TestTask::new("sync", TaskType::CargoSync, &log)));
        open_gate.send(()).unwrap();
        assert!(queue.wait_until_empty(TIMEOUT));
        assert_eq!(
            *log.lock(),
            [
                "gate run",
                "gate success",
                "clear run",
                "clear success",
                "sync run",
                "sync success"
            ]
        );
        log.lock().clear();

        let (running, started) = TestTask::new("full", TaskType::MacrosFull, &log).blocking();
        queue.run(Box::new(running));
        started.recv_timeout(TIMEOUT).unwrap();
        queue.run(Box::new(TestTask::new(
            "unprocessed",
            TaskType::MacrosUnprocessed,
            &log,
        )));
        assert!(queue.wait_until_empty(TIMEOUT));
        assert_eq!(
            *log.lock(),
            [
                "full run",
                "full cancel",
                "unprocessed run",
                "unprocessed success"
            ]
        );

        let (independent, started) =
            TestTask::new("independent", TaskType::Independent, &log).blocking();
        queue.run(Box::new(independent));
        started.recv_timeout(TIMEOUT).unwrap();
        queue.cancel_tasks(TaskType::CargoSync);
        assert!(!queue.is_empty());
        queue.dispose();
        assert!(queue.wait_until_empty(TIMEOUT));
        assert_eq!(
            log.lock().last().map(String::as_str),
            Some("independent cancel")
        );
    }

    #[test]
    fn dispose_drops_pending_tasks() {
        let log = log();
        let queue = RsBackgroundTaskQueue::default();
        let (running, started) = TestTask::new("running", TaskType::Independent, &log).blocking();
        queue.run(Box::new(running));
        started.recv_timeout(TIMEOUT).unwrap();
        queue.run(Box::new(TestTask::new(
            "pending",
            TaskType::Independent,
            &log,
        )));
        queue.dispose();
        assert!(queue.wait_until_empty(TIMEOUT));
        queue.run(Box::new(TestTask::new("late", TaskType::Independent, &log)));
        assert!(queue.is_empty());
        assert_eq!(*log.lock(), ["running run", "running cancel"]);
    }

    #[test]
    fn sync_tasks_in_unit_tests() {
        crate::openapiext::set_unit_test_mode(true);
        let log = log();
        let queue = RsBackgroundTaskQueue::default();
        let mut task = TestTask::new("sync", TaskType::CargoSync, &log);
        task.run_sync_in_unit_tests = true;
        queue.run(Box::new(task));
        assert_eq!(*log.lock(), ["sync run", "sync success"]);
    }

    struct TestDumbService {
        smart: Receiver<()>,
    }

    impl DumbService for TestDumbService {
        fn is_dumb(&self) -> bool {
            true
        }

        fn wait_for_smart_mode(&self, token: &CancellationToken) {
            while !token.is_cancelled() {
                if self.smart.recv_timeout(Duration::from_millis(1)).is_ok() {
                    return;
                }
            }
        }
    }

    #[test]
    fn waits_for_smart_mode() {
        let log = log();
        let (become_smart, smart) = unbounded();
        let queue = RsBackgroundTaskQueue::new(Some(Arc::new(TestDumbService { smart })));
        let mut task = TestTask::new("smart", TaskType::Independent, &log);
        task.wait_for_smart_mode = true;
        queue.run(Box::new(task));
        assert!(!queue.wait_until_empty(Duration::from_millis(50)));
        assert!(log.lock().is_empty());
        become_smart.send(()).unwrap();
        assert!(queue.wait_until_empty(TIMEOUT));
        assert_eq!(*log.lock(), ["smart run", "smart success"]);

        let mut cancelled = TestTask::new("cancelled", TaskType::MacrosFull, &log);
        cancelled.wait_for_smart_mode = true;
        queue.run(Box::new(cancelled));
        queue.cancel_tasks(TaskType::CargoSync);
        assert!(queue.wait_until_empty(TIMEOUT));
        assert_eq!(log.lock().len(), 2);
    }
}
