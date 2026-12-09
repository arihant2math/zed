//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/lineMarkers/CargoTestRunLineMarkerContributor.kt

use rover_core::psi::element::{PsiNode, RsNode};
use rover_db::RoverDb;
use rover_syntax::red::SyntaxElement;

use crate::line_markers::{RunLineMarkerIcon, RunLineMarkerInfo};

/// Provides run gutter icons for tests, benchmarks and doctests.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct CargoTestRunLineMarkerContributor;

impl CargoTestRunLineMarkerContributor {
    pub fn get_info(&self, db: &RoverDb, element: &SyntaxElement) -> Option<RunLineMarkerInfo> {
        todo!()
    }

    /// The icon showing the result of the last run of the test `source_element` is the
    /// source of: a qualified named element or a doc code fence.
    pub fn get_test_state_icon(
        db: &RoverDb,
        source_element: &PsiNode<RsNode>,
    ) -> Option<RunLineMarkerIcon> {
        todo!()
    }
}
