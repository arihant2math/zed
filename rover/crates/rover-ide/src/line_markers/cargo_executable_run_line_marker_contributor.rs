//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/lineMarkers/CargoExecutableRunLineMarkerContributor.kt

use rover_db::RoverDb;
use rover_syntax::red::SyntaxElement;
use smol_str::SmolStr;

/// The icon of a run gutter marker.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RunLineMarkerIcon {
    /// `AllIcons.RunConfigurations.TestState.Run`.
    Run,
    /// `CargoIcons.TEST`: no test result is known.
    Test,
    /// `CargoIcons.TEST_GREEN`.
    TestGreen,
    /// `CargoIcons.TEST_RED`.
    TestRed,
}

/// An action running a configuration with some executor, IntelliJ's `ExecutorAction`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ExecutorAction {
    pub executor_id: SmolStr,
    pub order: u32,
}

impl ExecutorAction {
    /// The actions of the executors that can run configurations, starting from the one
    /// with the given order.
    pub fn get_actions(order: u32) -> Vec<ExecutorAction> {
        todo!()
    }

    /// The presentable text of the action applied to `element`, if it is applicable.
    pub fn get_text(&self, db: &RoverDb, element: &SyntaxElement) -> Option<String> {
        todo!()
    }
}

/// The result of a run line marker contributor, IntelliJ's `RunLineMarkerContributor.Info`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunLineMarkerInfo {
    pub icon: Option<RunLineMarkerIcon>,
    pub tooltip: String,
    pub actions: Vec<ExecutorAction>,
}

/// Provides a run gutter icon for the `main` function of a binary target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct CargoExecutableRunLineMarkerContributor;

impl CargoExecutableRunLineMarkerContributor {
    pub fn get_info(&self, db: &RoverDb, element: &SyntaxElement) -> Option<RunLineMarkerInfo> {
        todo!()
    }
}
