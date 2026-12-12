//! The data-driven runner of the extracted intellij-rust test corpus in
//! `rover/testdata/intellij/`: literal test methods run directly from JSON through drivers keyed
//! by test base class and callee, with their annotations turned into a [`TestConfig`].

mod config;
mod corpus;
mod drivers;
mod runner;

pub use self::config::{Expectation, experiment_id, test_config};
pub use self::corpus::{
    Annotation, Arg, Call, CorpusClass, CorpusFile, TestMethod, corpus_files, corpus_subclasses,
    corpus_subclasses_with_base_args, parser_fixtures,
};
pub use self::drivers::{annotation_base, completion_base};
pub use self::runner::CorpusRunner;

use std::fmt;
use std::panic;
use std::sync::Arc;

use crate::fixture::{RsTestBase, TestConfig};
use crate::hooks::HookError;

/// Why a test method cannot run from the corpus.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unsupported(pub String);

impl Unsupported {
    pub fn new(reason: impl Into<String>) -> Unsupported {
        Unsupported(reason.into())
    }
}

impl fmt::Display for Unsupported {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// What a driver gets to run one call.
pub struct DriverContext<'a> {
    pub runner: &'a CorpusRunner,
    pub file: &'a CorpusFile,
    pub method: &'a TestMethod,
    pub call: &'a Call,
    pub config: TestConfig,
}

impl DriverContext<'_> {
    pub fn base(&self) -> RsTestBase {
        RsTestBase::new()
            .named(&self.method.name)
            .with_config(self.config.clone())
    }
}

/// Runs one call of a test method; fails by panicking.
pub type Driver = fn(&DriverContext<'_>) -> Result<(), Unsupported>;

/// What a hand-ported test method gets to run.
pub struct MethodContext<'a> {
    pub runner: &'a CorpusRunner,
    pub file: &'a CorpusFile,
    pub method: &'a TestMethod,
    pub config: TestConfig,
}

impl MethodContext<'_> {
    pub fn base(&self) -> RsTestBase {
        RsTestBase::new()
            .named(&self.method.name)
            .with_config(self.config.clone())
    }

    /// Runs `body` on a fixture of this test, like `runTestRunnable`.
    #[track_caller]
    pub fn run(&self, body: impl Fn(&mut crate::fixture::TestFixture)) {
        self.base().run(body);
    }

    /// Calls the helper `callee` of the test class with `args` through the driver of literal
    /// calls, for test methods computing the arguments of their helper calls.
    #[track_caller]
    pub fn call(&self, callee: &str, args: Vec<Arg>) {
        let call = Call {
            callee: callee.to_owned(),
            args,
            defined_in: None,
            type_args: Vec::new(),
        };
        let Some(driver) = self.runner.find_driver(self.file, &call, true) else {
            panic::panic_any(HookError::Unsupported(format!(
                "no driver for `{}.{callee}`",
                self.file.class
            )));
        };
        let result = driver(&DriverContext {
            runner: self.runner,
            file: self.file,
            method: self.method,
            call: &call,
            config: self.config.clone(),
        });
        if let Err(reason) = result {
            panic::panic_any(HookError::Unsupported(reason.0));
        }
    }
}

impl<'a> MethodContext<'a> {
    /// This context with `set_up` run when fixtures are set up, like a `with...` helper
    /// wrapping the test body.
    pub fn with_set_up(
        &self,
        set_up: impl Fn(&mut crate::fixture::TestFixture) + Send + Sync + 'static,
    ) -> MethodContext<'a> {
        let mut config = self.config.clone();
        config.set_up.push(Arc::new(set_up));
        MethodContext {
            runner: self.runner,
            file: self.file,
            method: self.method,
            config,
        }
    }

    /// [`MethodContext::call`] with string arguments.
    #[track_caller]
    pub fn call_str(&self, callee: &str, args: &[&str]) {
        self.call(callee, args.iter().map(|it| Arg::string(*it)).collect());
    }
}

impl Arg {
    /// A string argument.
    pub fn string(value: impl Into<String>) -> Arg {
        Arg::String {
            value: value.into(),
        }
    }

    /// A `listOf(...)` of strings.
    pub fn strings<S: Into<String>>(values: impl IntoIterator<Item = S>) -> Arg {
        Arg::Call {
            callee: "listOf".to_owned(),
            args: values.into_iter().map(Arg::string).collect(),
        }
    }

    /// A named argument.
    pub fn named(name: &str, value: Arg) -> Arg {
        Arg::Named {
            name: name.to_owned(),
            value: Box::new(value),
        }
    }

    /// A literal like `true` or `5`.
    pub fn literal(value: impl Into<serde_json::Value>) -> Arg {
        Arg::Literal {
            value: value.into(),
        }
    }

    /// A symbol like `Foo::class` or `Enum.VARIANT`.
    pub fn symbol(name: &str) -> Arg {
        Arg::Symbol {
            name: name.to_owned(),
        }
    }
}

/// The hand port of a test method as a plain function; fails by panicking.
pub type PortedTest = fn(&MethodContext<'_>);

/// The name under which a Kotlin test method is ported: `test foo::Bar()` becomes
/// `test_foo_bar`, the name of the Rust function porting it.
pub fn ported_name(kotlin_method: &str) -> String {
    let mut name = String::with_capacity(kotlin_method.len());
    for c in kotlin_method.chars() {
        if c.is_ascii_alphanumeric() {
            name.push(c.to_ascii_lowercase());
        } else if !name.is_empty() && !name.ends_with('_') {
            name.push('_');
        }
    }
    while name.ends_with('_') {
        name.pop();
    }
    name
}

/// Registers hand-ported test methods of a Kotlin test class, each a [`PortedTest`] named
/// after the [`ported_name`] of its method:
/// `register_ported!(runner, "RsDbgFilterTest", [test_dbg_with_argument, ...])`.
#[macro_export]
macro_rules! register_ported {
    ($runner:expr, $class:literal, [$($test:path),* $(,)?]) => {
        $(
            $runner.register_ported(
                $class,
                ::std::stringify!($test).rsplit("::").next().unwrap_or_default().trim(),
                $test,
            );
        )*
    };
}

/// Why a test cannot run here, given its configuration.
pub type SkipTestReason = fn(&RsTestBase) -> Option<String>;

/// A hand-ported test method, for methods that are not fully literal; fails by panicking.
pub type MethodDriver = Box<dyn Fn(&MethodContext<'_>) -> Result<(), Unsupported> + Send + Sync>;

/// The outcome of one test method.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Passed,
    /// The descriptor or configuration cannot run here (no toolchain, wrapping skipped...).
    Skipped(String),
    /// The method is not fully literal and must be ported by hand.
    NonLiteral,
    /// No driver, an unknown annotation argument, or an engine hook that is not wired.
    Unsupported(String),
    /// `@Ignore`d upstream.
    Ignored(String),
    /// An assertion of the test failed.
    Failed(String),
    /// The engine panicked.
    Panicked(String),
}

/// The outcome of one test method with its identity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MethodResult {
    pub file: String,
    pub method: String,
    pub outcome: Outcome,
}

/// The outcomes of a corpus run.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CorpusReport {
    pub results: Vec<MethodResult>,
}

impl CorpusReport {
    pub fn count(&self, predicate: impl Fn(&Outcome) -> bool) -> usize {
        self.results
            .iter()
            .filter(|it| predicate(&it.outcome))
            .count()
    }

    pub fn failures(&self) -> impl Iterator<Item = &MethodResult> {
        self.results
            .iter()
            .filter(|it| matches!(it.outcome, Outcome::Failed(_) | Outcome::Panicked(_)))
    }

    pub fn summary(&self) -> String {
        format!(
            "{} passed, {} failed, {} skipped, {} unsupported, {} non-literal",
            self.count(|it| *it == Outcome::Passed),
            self.count(|it| matches!(it, Outcome::Failed(_) | Outcome::Panicked(_))),
            self.count(|it| matches!(it, Outcome::Skipped(_))),
            self.count(|it| matches!(it, Outcome::Unsupported(_))),
            self.count(|it| *it == Outcome::NonLiteral),
        )
    }
}

#[cfg(test)]
mod tests;
