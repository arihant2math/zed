//! The corpus runner: driver lookup and the execution of test methods.

use std::panic::{self, AssertUnwindSafe};
use std::sync::Arc;
use std::time::Duration;

use rustc_hash::FxHashMap;
use smol_str::SmolStr;

use super::drivers::register_drivers;
use crate::corpus::take_recorded_panic;
use crate::fixture::RsTestBase;
use crate::hooks::{HookError, TestEngineHooks, engine_hooks};
use crate::json_runner::{
    Call, CorpusFile, CorpusReport, Driver, DriverContext, Expectation, MethodContext,
    MethodDriver, MethodResult, Outcome, PortedTest, SkipTestReason, TestMethod, Unsupported,
    ported_name, test_config,
};
use crate::stdlib_cache::test_toolchain;
use crate::toolchain::RsWithToolchainTestBase;
use crate::util::panic_message;

/// Runs corpus test methods through drivers keyed by `(class, callee)`, where the class is
/// the test class or one of its base classes.
pub struct CorpusRunner {
    drivers: FxHashMap<(SmolStr, SmolStr), Driver>,
    non_literal_drivers: FxHashMap<(SmolStr, SmolStr), Driver>,
    methods: FxHashMap<(SmolStr, SmolStr), MethodDriver>,
    dropped: FxHashMap<(SmolStr, SmolStr), SmolStr>,
    supported_deferred: Vec<SmolStr>,
    skip_reasons: FxHashMap<SmolStr, SkipTestReason>,
    timeouts: FxHashMap<SmolStr, Duration>,
    toolchain_dependent: FxHashMap<(SmolStr, SmolStr), ToolchainDependency>,
    hooks: Arc<dyn TestEngineHooks>,
}

/// The Rust release whose standard library or tools no longer produce what a test expects.
#[derive(Debug, Clone)]
struct ToolchainDependency {
    since: (u64, u64),
    change: SmolStr,
}

impl Default for CorpusRunner {
    fn default() -> CorpusRunner {
        CorpusRunner::new(engine_hooks())
    }
}

impl CorpusRunner {
    /// A runner with the drivers of the typed test bases.
    pub fn new(hooks: Arc<dyn TestEngineHooks>) -> CorpusRunner {
        let mut runner = CorpusRunner {
            drivers: FxHashMap::default(),
            non_literal_drivers: FxHashMap::default(),
            methods: FxHashMap::default(),
            dropped: FxHashMap::default(),
            supported_deferred: Vec::new(),
            skip_reasons: FxHashMap::default(),
            timeouts: FxHashMap::default(),
            toolchain_dependent: FxHashMap::default(),
            hooks,
        };
        register_drivers(&mut runner);
        runner
    }

    /// Registers `driver` for calls of `callee` in tests extending (or being) `class`.
    pub fn register(&mut self, class: &str, callee: &str, driver: Driver) {
        self.drivers
            .insert((SmolStr::new(class), SmolStr::new(callee)), driver);
    }

    /// Registers the hand-ported test method `method` of `class` (or of classes extending it).
    /// Methods match by their Kotlin name, else by their [`ported_name`].
    #[track_caller]
    pub fn register_method(
        &mut self,
        class: &str,
        method: &str,
        driver: impl Fn(&MethodContext<'_>) -> Result<(), Unsupported> + Send + Sync + 'static,
    ) {
        let previous = self.methods.insert(
            (SmolStr::new(class), SmolStr::new(method)),
            Box::new(driver),
        );
        assert!(previous.is_none(), "`{class}.{method}` is ported twice");
    }

    /// Registers the hand port of the method of `class` whose Kotlin name or [`ported_name`]
    /// is `name`.
    #[track_caller]
    pub fn register_ported(&mut self, class: &str, name: &str, test: PortedTest) {
        self.register_method(class, name, move |ctx| {
            test(ctx);
            Ok(())
        });
    }

    /// Marks the method `method` of `class` as testing a part of the plugin that is dropped by
    /// design, like a Swing settings page; it is reported as ignored.
    #[track_caller]
    pub fn register_dropped(&mut self, class: &str, method: &str, reason: &str) {
        let previous = self.dropped.insert(
            (SmolStr::new(class), SmolStr::new(method)),
            SmolStr::new(reason),
        );
        assert!(previous.is_none(), "`{class}.{method}` is dropped twice");
    }

    /// The hand-ported and dropped methods as `(class, Kotlin or ported name)` pairs.
    pub fn ported_methods(&self) -> impl Iterator<Item = (&str, &str)> {
        self.methods
            .keys()
            .chain(self.dropped.keys())
            .map(|(class, name)| (class.as_str(), name.as_str()))
    }

    /// Registers `driver` for calls of `callee` in methods of `class` (or of classes extending
    /// it) that are not fully literal, for classes whose non-literal methods consist only of
    /// such calls, with `code` arguments the driver understands; drivers registered for the
    /// class `*` apply to every class.
    pub fn register_non_literal(&mut self, class: &str, callee: &str, driver: Driver) {
        self.non_literal_drivers
            .insert((SmolStr::new(class), SmolStr::new(callee)), driver);
    }

    /// Runs the tests of the Kotlin files below `prefix` although the plan defers them: the
    /// harness supports them now.
    pub fn support_deferred(&mut self, prefix: &str) {
        self.supported_deferred.push(SmolStr::new(prefix));
    }

    /// Skips the tests of `class` (or of classes extending it) for which `reason` gives a
    /// reason, like an override of `runTestRunnable` returning early.
    pub fn register_skip_reason(&mut self, class: &str, reason: SkipTestReason) {
        self.skip_reasons.insert(SmolStr::new(class), reason);
    }

    /// Gives the tests of `class` (or of classes extending it) `timeout` instead of the shorter
    /// default timeout of the corpus, for tests that take long by design, like the performance
    /// tests, which JUnit runs without a time limit.
    pub fn register_timeout(&mut self, class: &str, timeout: Duration) {
        self.timeouts.insert(SmolStr::new(class), timeout);
    }

    /// The timeout registered for the nearest class of `class_chain`, a class and its base
    /// classes.
    pub fn timeout<'a>(&self, class_chain: impl IntoIterator<Item = &'a str>) -> Option<Duration> {
        class_chain
            .into_iter()
            .find_map(|class| self.timeouts.get(class).copied())
    }

    /// Marks the method `method` of `class` as expecting the standard library or the tools of
    /// Rust releases before `since` (`major.minor`), which `change` changed. Like a
    /// `@MaxRustcVersion` annotation, the test is skipped when the toolchain of the machine is
    /// at least that new.
    #[track_caller]
    pub fn register_toolchain_dependent(
        &mut self,
        class: &str,
        method: &str,
        since: &str,
        change: &str,
    ) {
        let (major, minor) = since
            .split_once('.')
            .and_then(|(major, minor)| Some((major.parse().ok()?, minor.parse().ok()?)))
            .unwrap_or_else(|| panic!("`{since}` is not a `major.minor` Rust release"));
        let previous = self.toolchain_dependent.insert(
            (SmolStr::new(class), SmolStr::new(method)),
            ToolchainDependency {
                since: (major, minor),
                change: SmolStr::new(change),
            },
        );
        assert!(
            previous.is_none(),
            "`{class}.{method}` is registered as toolchain dependent twice"
        );
    }

    /// Why the method cannot run with the toolchain of the machine, see
    /// [`CorpusRunner::register_toolchain_dependent`].
    fn toolchain_skip_reason(&self, file: &CorpusFile, method: &TestMethod) -> Option<String> {
        let dependency = file.class_chain().find_map(|class| {
            self.toolchain_dependent
                .get(&(SmolStr::new(class), SmolStr::new(&method.name)))
        })?;
        let version = &test_toolchain()?
            .rustc_info
            .as_ref()?
            .version
            .as_ref()?
            .semver;
        let (major, minor) = dependency.since;
        ((version.major, version.minor) >= dependency.since).then(|| {
            format!(
                "Rust {major}.{minor} changed {}; the test expects an older release, {version} found",
                dependency.change
            )
        })
    }

    /// Whether the tests of the Kotlin file `kotlin` run although the plan defers them.
    pub fn supports_deferred(&self, kotlin: &str) -> bool {
        self.supported_deferred
            .iter()
            .any(|prefix| kotlin.starts_with(prefix.as_str()))
    }

    fn method_driver(&self, file: &CorpusFile, method: &TestMethod) -> Option<&MethodDriver> {
        file.class_chain().find_map(|class| {
            let class = SmolStr::new(class);
            self.methods
                .get(&(class.clone(), SmolStr::new(&method.name)))
                .or_else(|| {
                    self.methods
                        .get(&(class, SmolStr::new(ported_name(&method.name))))
                })
        })
    }

    fn driver(&self, file: &CorpusFile, method: &TestMethod, call: &Call) -> Option<Driver> {
        self.find_driver(file, call, method.fully_literal)
    }

    /// The driver of `call` in `file`, for literal calls or for calls of methods that are not
    /// fully literal.
    pub fn find_driver(&self, file: &CorpusFile, call: &Call, literal: bool) -> Option<Driver> {
        let (drivers, any_class) = if literal {
            (&self.drivers, None)
        } else {
            (&self.non_literal_drivers, Some("*"))
        };
        file.class_chain()
            .chain(call.defined_in.as_deref())
            .chain(any_class)
            .find_map(|class| {
                drivers
                    .get(&(SmolStr::new(class), SmolStr::new(&call.callee)))
                    .copied()
            })
    }

    /// Whether the method can run here: it is fully literal, ported by hand, or consists of
    /// calls with drivers for methods that are not fully literal.
    pub fn handles(&self, file: &CorpusFile, method: &TestMethod) -> bool {
        method.fully_literal
            || self.method_driver(file, method).is_some()
            || (!method.calls.is_empty()
                && method
                    .calls
                    .iter()
                    .all(|call| self.driver(file, method, call).is_some()))
    }

    /// Runs one test method.
    pub fn run_method(&self, file: &CorpusFile, method: &TestMethod) -> Outcome {
        let ignored = file
            .class_annotations
            .iter()
            .chain(&method.annotations)
            .any(|it| it.name == "Ignore");
        if ignored {
            return Outcome::Ignored("ignored upstream".to_owned());
        }
        if let Some(reason) = self
            .dropped
            .get(&(SmolStr::new(&file.class), SmolStr::new(&method.name)))
        {
            return Outcome::Ignored(format!("dropped by design: {reason}"));
        }
        if !self.handles(file, method) {
            return Outcome::NonLiteral;
        }
        let method_driver = self.method_driver(file, method);
        let (mut config, expectation) = match test_config(file, method, &*self.hooks) {
            Ok(it) => it,
            Err(reason) => return Outcome::Unsupported(reason.0),
        };
        config.hooks = Some(self.hooks.clone());
        if file.class_chain().any(|it| it == "RsWithToolchainTestBase") {
            let base = RsWithToolchainTestBase::new(
                RsTestBase::new()
                    .named(&method.name)
                    .with_config(config.clone()),
            );
            if let Some(reason) = base.skip_test_reason() {
                return Outcome::Skipped(reason);
            }
        } else {
            let probe = RsTestBase::new().with_config(config.clone());
            if let Some(reason) = probe.skip_test_reason() {
                return Outcome::Skipped(reason);
            }
        }
        if let Some(reason) = self.toolchain_skip_reason(file, method) {
            return Outcome::Skipped(reason);
        }
        let base = RsTestBase::new()
            .named(&method.name)
            .with_config(config.clone());
        let class_skip_reason = file
            .class_chain()
            .filter_map(|class| self.skip_reasons.get(class))
            .find_map(|reason| reason(&base));
        if let Some(reason) = class_skip_reason {
            return Outcome::Skipped(reason);
        }
        let mut drivers = Vec::with_capacity(method.calls.len());
        if method_driver.is_none() {
            for call in &method.calls {
                match self.driver(file, method, call) {
                    Some(driver) => drivers.push((call, driver)),
                    None => {
                        return Outcome::Unsupported(format!(
                            "no driver for `{}.{}`",
                            file.class, call.callee
                        ));
                    }
                }
            }
        }
        take_recorded_panic();
        let result = panic::catch_unwind(AssertUnwindSafe(|| {
            if let Some(method_driver) = method_driver {
                return method_driver(&MethodContext {
                    runner: self,
                    file,
                    method,
                    config: config.clone(),
                });
            }
            for (call, driver) in &drivers {
                let ctx = DriverContext {
                    runner: self,
                    file,
                    method,
                    call,
                    config: config.clone(),
                };
                driver(&ctx)?;
            }
            Ok::<(), Unsupported>(())
        }));
        match (result, expectation) {
            (Ok(Err(reason)), _) => Outcome::Unsupported(reason.0),
            (Ok(Ok(())), Expectation::Success) => Outcome::Passed,
            (Ok(Ok(())), Expectation::Failure) => {
                Outcome::Failed("expected the test to fail".to_owned())
            }
            (Err(payload), expectation) => match payload.downcast::<HookError>() {
                Ok(error) => Outcome::Unsupported(error.to_string()),
                Err(_) if expectation == Expectation::Failure => Outcome::Passed,
                Err(payload) => {
                    let message = panic_message(payload.as_ref());
                    match take_recorded_panic() {
                        Some(recorded) if !recorded.is_test_failure() => {
                            Outcome::Panicked(format!(
                                "panicked at {}:{}:{}: {message}",
                                recorded.file, recorded.line, recorded.column
                            ))
                        }
                        _ => Outcome::Failed(message),
                    }
                }
            },
        }
    }

    /// Runs all methods of a corpus file.
    pub fn run_file(&self, file: &CorpusFile) -> CorpusReport {
        CorpusReport {
            results: file
                .methods
                .iter()
                .map(|method| MethodResult {
                    file: file.file.clone(),
                    method: method.name.clone(),
                    outcome: self.run_method(file, method),
                })
                .collect(),
        }
    }
}
