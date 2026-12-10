//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/experiments/RsExperiments.kt

use std::cell::RefCell;
use std::marker::PhantomData;
use std::sync::LazyLock;

use parking_lot::RwLock;
use rustc_hash::FxHashMap;
use smol_str::SmolStr;

pub struct RsExperiments;

impl RsExperiments {
    pub const BUILD_TOOL_WINDOW: &str = "org.rust.cargo.build.tool.window";
    pub const EVALUATE_BUILD_SCRIPTS: &str = "org.rust.cargo.evaluate.build.scripts";
    pub const CARGO_FEATURES_SETTINGS_GUTTER: &str = "org.rust.cargo.features.settings.gutter";
    /// The master switch of procedural macro expansion; each kind of proc macro can be turned off
    /// separately with [`Self::FN_LIKE_PROC_MACROS`], [`Self::DERIVE_PROC_MACROS`] and
    /// [`Self::ATTR_PROC_MACROS`].
    pub const PROC_MACROS: &str = "org.rust.macros.proc";
    pub const FN_LIKE_PROC_MACROS: &str = "org.rust.macros.proc.function-like";
    pub const DERIVE_PROC_MACROS: &str = "org.rust.macros.proc.derive";
    pub const ATTR_PROC_MACROS: &str = "org.rust.macros.proc.attr";
    pub const FETCH_ACTUAL_STDLIB_METADATA: &str = "org.rust.cargo.fetch.actual.stdlib.metadata";
    pub const CRATES_LOCAL_INDEX: &str = "org.rust.crates.local.index";
    pub const WSL_TOOLCHAIN: &str = "org.rust.wsl";
    pub const EMULATE_TERMINAL: &str = "org.rust.cargo.emulate.terminal";
    pub const INTENTIONS_IN_FN_LIKE_MACROS: &str = "org.rust.ide.intentions.macros.function-like";
    pub const SSR: &str = "org.rust.ssr";
    pub const SOURCE_BASED_COVERAGE: &str = "org.rust.coverage.source";
    pub const MIR_MOVE_ANALYSIS: &str = "org.rust.mir.move-analysis";
    pub const MIR_BORROW_CHECK: &str = "org.rust.mir.borrow-check";

    /// All experimental features with their rollout from `META-INF/rust-core.xml` and
    /// `resources-stable/META-INF/experiments.xml`.
    pub const ALL: &[ExperimentalFeature] = &[
        ExperimentalFeature::new(RsExperiments::BUILD_TOOL_WINDOW, true, 100),
        ExperimentalFeature::new(RsExperiments::EVALUATE_BUILD_SCRIPTS, true, 100),
        ExperimentalFeature::new(RsExperiments::CARGO_FEATURES_SETTINGS_GUTTER, false, 0),
        ExperimentalFeature::new(RsExperiments::PROC_MACROS, true, 100),
        ExperimentalFeature::new(RsExperiments::FN_LIKE_PROC_MACROS, true, 100),
        ExperimentalFeature::new(RsExperiments::DERIVE_PROC_MACROS, true, 100),
        ExperimentalFeature::new(RsExperiments::ATTR_PROC_MACROS, true, 100),
        ExperimentalFeature::new(RsExperiments::FETCH_ACTUAL_STDLIB_METADATA, true, 100),
        ExperimentalFeature::new(RsExperiments::CRATES_LOCAL_INDEX, true, 100),
        ExperimentalFeature::new(RsExperiments::WSL_TOOLCHAIN, true, 100),
        ExperimentalFeature::new(RsExperiments::EMULATE_TERMINAL, false, 0),
        ExperimentalFeature::new(RsExperiments::INTENTIONS_IN_FN_LIKE_MACROS, false, 0),
        ExperimentalFeature::new(RsExperiments::SSR, false, 0),
        ExperimentalFeature::new(RsExperiments::SOURCE_BASED_COVERAGE, false, 0),
        ExperimentalFeature::new(RsExperiments::MIR_MOVE_ANALYSIS, true, 100),
        ExperimentalFeature::new(RsExperiments::MIR_BORROW_CHECK, true, 100),
    ];

    pub fn feature(id: &str) -> Option<&'static ExperimentalFeature> {
        RsExperiments::ALL.iter().find(|feature| feature.id == id)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExperimentalFeature {
    pub id: &'static str,
    /// Whether the feature is meant to be enabled in stable releases. Enabled features without
    /// this flag are worth mentioning in bug reports.
    pub enabled_in_stable: bool,
    pub percent_of_users: u8,
}

impl ExperimentalFeature {
    const fn new(
        id: &'static str,
        enabled_in_stable: bool,
        percent_of_users: u8,
    ) -> ExperimentalFeature {
        ExperimentalFeature {
            id,
            enabled_in_stable,
            percent_of_users,
        }
    }

    /// Whether the feature is enabled unless overridden. Rover has no user bucketing, so only
    /// features rolled out to everyone are enabled.
    pub const fn is_enabled_by_default(&self) -> bool {
        self.percent_of_users >= 100
    }
}

static GLOBAL_OVERRIDES: LazyLock<RwLock<FxHashMap<SmolStr, bool>>> =
    LazyLock::new(Default::default);

thread_local! {
    static THREAD_OVERRIDES: RefCell<Vec<(SmolStr, bool)>> = const { RefCell::new(Vec::new()) };
}

/// The enabled state of experimental features, the equivalent of IntelliJ's `Experiments`.
///
/// States are resolved from the innermost thread-local override (used by tests, so that tests
/// running in parallel do not interfere), then the process-wide overrides (user settings), then
/// the registered default.
pub struct Experiments;

impl Experiments {
    pub fn is_feature_enabled(feature_id: &str) -> bool {
        let thread_override = THREAD_OVERRIDES.with(|overrides| {
            overrides
                .borrow()
                .iter()
                .rev()
                .find(|(id, _)| id == feature_id)
                .map(|&(_, enabled)| enabled)
        });
        if let Some(enabled) = thread_override {
            return enabled;
        }
        if let Some(&enabled) = GLOBAL_OVERRIDES.read().get(feature_id) {
            return enabled;
        }
        RsExperiments::feature(feature_id).is_some_and(ExperimentalFeature::is_enabled_by_default)
    }

    pub fn set_feature_enabled(feature_id: &str, enabled: bool) {
        GLOBAL_OVERRIDES
            .write()
            .insert(SmolStr::new(feature_id), enabled);
    }

    /// Drops the process-wide override of a feature, restoring its default.
    pub fn reset_feature(feature_id: &str) {
        GLOBAL_OVERRIDES.write().remove(feature_id);
    }

    /// Overrides a feature on the current thread until the returned guard is dropped.
    pub fn override_on_thread(feature_id: &str, enabled: bool) -> FeatureOverrideGuard {
        let previous_len = THREAD_OVERRIDES.with(|overrides| {
            let mut overrides = overrides.borrow_mut();
            overrides.push((SmolStr::new(feature_id), enabled));
            overrides.len() - 1
        });
        FeatureOverrideGuard {
            previous_len,
            _not_send: PhantomData,
        }
    }
}

/// Restores the thread-local feature overrides when dropped, including during unwinding.
#[must_use]
pub struct FeatureOverrideGuard {
    previous_len: usize,
    _not_send: PhantomData<*const ()>,
}

impl Drop for FeatureOverrideGuard {
    fn drop(&mut self) {
        THREAD_OVERRIDES.with(|overrides| overrides.borrow_mut().truncate(self.previous_len));
    }
}

/// A snapshot of the thread-local overrides, for running work on other threads with the
/// features configured on the current one.
#[derive(Debug, Clone, Default)]
pub struct FeatureOverrides(Vec<(SmolStr, bool)>);

impl FeatureOverrides {
    pub fn current() -> FeatureOverrides {
        FeatureOverrides(THREAD_OVERRIDES.with(|overrides| overrides.borrow().clone()))
    }

    pub fn scope<R>(&self, f: impl FnOnce() -> R) -> R {
        let _guards: Vec<FeatureOverrideGuard> = self
            .0
            .iter()
            .map(|(id, enabled)| Experiments::override_on_thread(id, *enabled))
            .collect();
        f()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_follow_rollout() {
        assert!(Experiments::is_feature_enabled(RsExperiments::PROC_MACROS));
        assert!(Experiments::is_feature_enabled(
            RsExperiments::FN_LIKE_PROC_MACROS
        ));
        assert!(Experiments::is_feature_enabled(
            RsExperiments::DERIVE_PROC_MACROS
        ));
        assert!(Experiments::is_feature_enabled(
            RsExperiments::ATTR_PROC_MACROS
        ));
        assert!(!Experiments::is_feature_enabled(
            RsExperiments::SOURCE_BASED_COVERAGE
        ));
        assert!(!Experiments::is_feature_enabled("org.rust.unknown"));
        assert!(
            RsExperiments::feature(RsExperiments::EVALUATE_BUILD_SCRIPTS)
                .is_some_and(|it| it.enabled_in_stable)
        );
    }

    #[test]
    fn mir_analyses_are_enabled_by_default() {
        assert!(Experiments::is_feature_enabled(
            RsExperiments::MIR_MOVE_ANALYSIS
        ));
        assert!(Experiments::is_feature_enabled(
            RsExperiments::MIR_BORROW_CHECK
        ));
    }

    #[test]
    fn thread_overrides_nest_and_propagate() {
        let feature = RsExperiments::SOURCE_BASED_COVERAGE;
        {
            let _enabled = Experiments::override_on_thread(feature, true);
            assert!(Experiments::is_feature_enabled(feature));
            {
                let _disabled = Experiments::override_on_thread(feature, false);
                assert!(!Experiments::is_feature_enabled(feature));
            }
            assert!(Experiments::is_feature_enabled(feature));

            let overrides = FeatureOverrides::current();
            let on_worker = std::thread::spawn(move || {
                let before = Experiments::is_feature_enabled(feature);
                (
                    before,
                    overrides.scope(|| Experiments::is_feature_enabled(feature)),
                )
            });
            assert_eq!(on_worker.join().unwrap(), (false, true));
        }
        assert!(!Experiments::is_feature_enabled(feature));
    }

    #[test]
    fn global_overrides() {
        let feature = RsExperiments::SSR;
        Experiments::set_feature_enabled(feature, true);
        assert!(Experiments::is_feature_enabled(feature));
        {
            let _disabled = Experiments::override_on_thread(feature, false);
            assert!(!Experiments::is_feature_enabled(feature));
        }
        Experiments::reset_feature(feature);
        assert!(!Experiments::is_feature_enabled(feature));
    }
}
