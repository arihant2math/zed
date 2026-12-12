//! Ported from intellij-rust: src/main/kotlin/org/rust/stdext/Profiling.kt

use std::cell::RefCell;
use std::fmt::Write;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use indexmap::IndexMap;
use parking_lot::Mutex;
use rustc_hash::FxHashMap;

/// Named wall-clock measurements in milliseconds.
#[derive(Debug, Default)]
pub struct Timings {
    values_total: IndexMap<String, u64>,
    invokes: FxHashMap<String, u64>,
}

impl Timings {
    pub fn new() -> Timings {
        Timings::default()
    }

    /// Measures a computation that runs at most once under `name`.
    pub fn measure<T>(&mut self, name: &str, f: impl FnOnce() -> T) -> T {
        debug_assert!(
            !self.values_total.contains_key(name),
            "`{name}` is already measured"
        );
        self.measure_internal(name, f)
    }

    /// Measures a computation that may run several times under `name`, reporting the average.
    pub fn measure_average<T>(&mut self, name: &str, f: impl FnOnce() -> T) -> T {
        self.measure_internal(name, f)
    }

    fn measure_internal<T>(&mut self, name: &str, f: impl FnOnce() -> T) -> T {
        let (result, time) = measure_time_millis(f);
        *self.values_total.entry(name.to_owned()).or_default() += time;
        *self.invokes.entry(name.to_owned()).or_default() += 1;
        result
    }

    /// Measures a computation that may run several times under `name`, reporting the sum.
    pub fn measure_sum<T>(&mut self, name: &str, f: impl FnOnce() -> T) -> T {
        let (result, time) = measure_time_millis(f);
        *self.values_total.entry(name.to_owned()).or_default() += time;
        self.invokes.insert(name.to_owned(), 1);
        result
    }

    pub fn values(&self) -> IndexMap<String, u64> {
        self.values_total
            .iter()
            .map(|(name, &sum)| {
                let invokes = self.invokes.get(name).copied().unwrap_or(1).max(1);
                (name.clone(), (sum as f64 / invokes as f64) as u64)
            })
            .collect()
    }
}

fn measure_time_millis<T>(f: impl FnOnce() -> T) -> (T, u64) {
    let start = Instant::now();
    let result = f();
    (result, start.elapsed().as_millis() as u64)
}

/// Collects [`Timings`] of several runs and reports their statistics.
#[derive(Debug, Default)]
pub(crate) struct ListTimings {
    timings: IndexMap<String, Vec<u64>>,
}

impl ListTimings {
    pub fn new() -> ListTimings {
        ListTimings::default()
    }

    pub fn add(&mut self, timings: &Timings) {
        for (name, value) in timings.values() {
            self.timings.entry(name).or_default().push(value);
        }
    }

    pub fn add_action(&mut self, action: impl FnOnce(&mut Timings)) {
        let mut timings = Timings::new();
        action(&mut timings);
        self.add(&timings);
    }

    /// Renders the statistics of every measurement as a table.
    pub fn render(&self) -> String {
        let header = ["LABEL", "MIN (ms)", "MAX (ms)", "AVG (ms)", "ERROR"].map(str::to_owned);
        let rows = self.timings.iter().filter_map(|(name, values)| {
            let statistics = Statistics::calculate(values)?;
            Some([
                name.clone(),
                statistics.min.to_string(),
                statistics.max.to_string(),
                (statistics.avg as i64).to_string(),
                format!("± {:.2}", statistics.standard_deviation),
            ])
        });
        let table: Vec<[String; 5]> = std::iter::once(header).chain(rows).collect();

        let mut widths = [0; 5];
        for row in &table {
            for (width, cell) in widths.iter_mut().zip(row) {
                *width = (*width).max(cell.chars().count());
            }
        }
        let mut result = String::new();
        for row in &table {
            let line: Vec<String> = row
                .iter()
                .zip(widths)
                .map(|(cell, width)| format!("{cell:<width$}"))
                .collect();
            writeln!(result, "{}", line.join(" ")).expect("writing to a String cannot fail");
        }
        result
    }

    /// Prints the table to stderr; stdout is reserved for protocol output.
    pub fn print(&self) {
        eprint!("{}", self.render());
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Statistics {
    pub min: u64,
    pub max: u64,
    pub avg: f64,
    pub standard_deviation: f64,
}

impl Statistics {
    /// Returns `None` for an empty sample. The deviation of a single value is `NaN`.
    pub fn calculate(values: &[u64]) -> Option<Statistics> {
        let min = *values.iter().min()?;
        let max = *values.iter().max()?;
        let count = values.len() as f64;
        let avg = values.iter().sum::<u64>() as f64 / count;
        let variance = if values.len() > 1 {
            values
                .iter()
                .map(|&value| (value as f64 - avg).powi(2))
                .sum::<f64>()
                / (count - 1.0)
        } else {
            f64::NAN
        };
        Some(Statistics {
            min,
            max,
            avg,
            standard_deviation: variance.sqrt(),
        })
    }
}

/// The default wall-clock budget of [`repeat_benchmark`], overridden by the environment variable
/// [`BENCHMARK_BUDGET_VAR`] (in seconds, `0` disables the budget).
const DEFAULT_BENCHMARK_BUDGET: Duration = Duration::from_secs(10);
pub(crate) const BENCHMARK_BUDGET_VAR: &str = "ROVER_BENCHMARK_BUDGET_SECS";

fn benchmark_budget() -> Option<Duration> {
    match std::env::var(BENCHMARK_BUDGET_VAR)
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
    {
        Some(0) => None,
        Some(seconds) => Some(Duration::from_secs(seconds)),
        None => Some(DEFAULT_BENCHMARK_BUDGET),
    }
}

/// Runs `action` `warmup_iterations` times and then `iterations` times, printing the statistics
/// of the measurements after every run.
///
/// The benchmark is limited by a wall-clock budget: no iteration is started that is expected to
/// end after it (judging by the previous one), but the first iteration always runs. This keeps
/// the benchmarks of workloads that are slow in the current build from running for minutes.
pub fn repeat_benchmark(
    warmup_iterations: usize,
    iterations: usize,
    mut action: impl FnMut(&mut Timings),
) {
    let mut budget = Budget::new(benchmark_budget());
    repeat_benchmark_internal(
        warmup_iterations,
        "Warmup iteration",
        &mut budget,
        &mut action,
    );
    repeat_benchmark_internal(iterations, "Iteration", &mut budget, &mut action);
}

struct Budget {
    limit: Option<Duration>,
    start: Instant,
    last_iteration: Duration,
    exhausted: bool,
}

impl Budget {
    fn new(limit: Option<Duration>) -> Budget {
        Budget {
            limit,
            start: Instant::now(),
            last_iteration: Duration::ZERO,
            exhausted: false,
        }
    }

    fn allows_another_iteration(&mut self) -> bool {
        if !self.exhausted
            && let Some(limit) = self.limit
            && self.start.elapsed() + self.last_iteration > limit
        {
            self.exhausted = true;
            tracing::info!("the benchmark time budget of {limit:?} is exhausted, stopping");
        }
        !self.exhausted
    }
}

fn repeat_benchmark_internal(
    times: usize,
    label: &str,
    budget: &mut Budget,
    action: &mut impl FnMut(&mut Timings),
) {
    let mut timings = ListTimings::new();
    for i in 0..times {
        if !budget.allows_another_iteration() {
            return;
        }
        tracing::debug!("{label} #{}", i + 1);
        let start = Instant::now();
        timings.add_action(&mut *action);
        budget.last_iteration = start.elapsed();
        timings.print();
    }
}

pub trait RsWatch: Sync {
    fn name(&self) -> &str;
    fn total_ns(&self) -> u64;
}

static WATCHES: Mutex<Vec<&'static dyn RsWatch>> = Mutex::new(Vec::new());

fn register_watch(watch: &'static dyn RsWatch, registered: &AtomicBool) {
    if !registered.swap(true, Ordering::AcqRel) {
        WATCHES.lock().push(watch);
    }
}

/// Reports the total time of every used watch, slowest first.
pub fn watches_report() -> String {
    let mut watches = WATCHES.lock().clone();
    watches.sort_by_key(|watch| std::cmp::Reverse(watch.total_ns()));
    let mut result = String::from("Watches:\n");
    for watch in watches {
        let ms = (watch.total_ns() / 1_000_000).to_string();
        writeln!(result, "  {ms:<4} ms {}", watch.name()).expect("writing to a String cannot fail");
    }
    result
}

/// Accumulates the time spent in all its measurements. Meant to be declared as a `static`.
#[derive(Debug)]
pub struct RsStopWatch {
    name: &'static str,
    total_ns: AtomicU64,
    registered: AtomicBool,
}

impl RsStopWatch {
    pub const fn new(name: &'static str) -> RsStopWatch {
        RsStopWatch {
            name,
            total_ns: AtomicU64::new(0),
            registered: AtomicBool::new(false),
        }
    }

    pub fn measure<T>(&'static self, block: impl FnOnce() -> T) -> T {
        register_watch(self, &self.registered);
        let start = Instant::now();
        let result = block();
        self.total_ns
            .fetch_add(start.elapsed().as_nanos() as u64, Ordering::Relaxed);
        result
    }
}

impl RsWatch for RsStopWatch {
    fn name(&self) -> &str {
        self.name
    }

    fn total_ns(&self) -> u64 {
        self.total_ns.load(Ordering::Relaxed)
    }
}

thread_local! {
    static NESTING: RefCell<FxHashMap<usize, u32>> = RefCell::default();
}

/// Decrements the nesting level of a watch on the current thread when dropped.
struct NestingGuard {
    watch: usize,
}

impl NestingGuard {
    /// Returns the guard and whether this is the outermost measurement on this thread.
    fn enter(watch: usize) -> (NestingGuard, bool) {
        let level = NESTING.with(|nesting| {
            let mut nesting = nesting.borrow_mut();
            let level = nesting.entry(watch).or_default();
            *level += 1;
            *level
        });
        (NestingGuard { watch }, level == 1)
    }
}

impl Drop for NestingGuard {
    fn drop(&mut self) {
        NESTING.with(|nesting| {
            let mut nesting = nesting.borrow_mut();
            if let Some(level) = nesting.get_mut(&self.watch) {
                *level -= 1;
                if *level == 0 {
                    nesting.remove(&self.watch);
                }
            }
        });
    }
}

/// Like [`RsStopWatch`], but only measures the outermost of nested measurements and only after
/// [`start`](Self::start) is called.
#[derive(Debug)]
pub struct RsReentrantStopWatch {
    name: &'static str,
    total_ns: AtomicU64,
    started: AtomicBool,
    registered: AtomicBool,
}

impl RsReentrantStopWatch {
    pub const fn new(name: &'static str) -> RsReentrantStopWatch {
        RsReentrantStopWatch {
            name,
            total_ns: AtomicU64::new(0),
            started: AtomicBool::new(false),
            registered: AtomicBool::new(false),
        }
    }

    pub fn start(&self) {
        self.started.store(true, Ordering::Relaxed);
    }

    pub fn measure<T>(&'static self, block: impl FnOnce() -> T) -> T {
        register_watch(self, &self.registered);
        let (_guard, outermost) = NestingGuard::enter(self as *const Self as usize);
        if outermost && self.started.load(Ordering::Relaxed) {
            let start = Instant::now();
            let result = block();
            self.total_ns
                .fetch_add(start.elapsed().as_nanos() as u64, Ordering::Relaxed);
            result
        } else {
            block()
        }
    }
}

impl RsWatch for RsReentrantStopWatch {
    fn name(&self) -> &str {
        self.name
    }

    fn total_ns(&self) -> u64 {
        self.total_ns.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timings_average_and_sum() {
        let mut timings = Timings::new();
        assert_eq!(timings.measure("once", || 1), 1);
        timings.measure_average("average", || ());
        timings.measure_average("average", || ());
        timings.measure_sum("sum", || ());
        timings.measure_sum("sum", || ());
        let values = timings.values();
        assert_eq!(
            values.keys().map(String::as_str).collect::<Vec<_>>(),
            ["once", "average", "sum"]
        );

        let mut list = ListTimings::new();
        list.add(&timings);
        list.add_action(|timings| {
            timings.measure("once", || ());
        });
        let table = list.render();
        assert!(table.starts_with("LABEL"));
        assert_eq!(table.lines().count(), 4);
    }

    #[test]
    fn statistics() {
        let statistics = Statistics::calculate(&[2, 4, 6]).unwrap();
        assert_eq!(
            (statistics.min, statistics.max, statistics.avg),
            (2, 6, 4.0)
        );
        assert_eq!(statistics.standard_deviation, 2.0);
        assert!(
            Statistics::calculate(&[1])
                .unwrap()
                .standard_deviation
                .is_nan()
        );
        assert_eq!(Statistics::calculate(&[]), None);
    }

    #[test]
    fn reentrant_watch_measures_outermost_only() {
        static WATCH: RsReentrantStopWatch = RsReentrantStopWatch::new("test watch");
        WATCH.measure(|| ());
        WATCH.start();
        let nested = WATCH.measure(|| WATCH.measure(|| 5));
        assert_eq!(nested, 5);
        assert!(watches_report().contains("test watch"));
        NESTING.with(|nesting| assert!(nesting.borrow().is_empty()));
    }
}
