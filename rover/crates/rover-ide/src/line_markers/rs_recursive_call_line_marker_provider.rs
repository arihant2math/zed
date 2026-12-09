//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/lineMarkers/RsRecursiveCallLineMarkerProvider.kt

use rover_base::bundle::RsBundle;
use rover_base::icons::{RsIcon, RsIcons};
use rover_core::resolve::ref_::RsReference;
use rover_db::RoverDb;
use rover_syntax::red::SyntaxElement;

use crate::line_markers::RsLineMarkerInfo;

/// Line marker provider that annotates recursive function and method calls with
/// an icon on the gutter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct RsRecursiveCallLineMarkerProvider;

impl RsRecursiveCallLineMarkerProvider {
    pub fn name(&self) -> String {
        RsBundle::message("gutter.rust.recursive.call.name", &[])
    }

    pub fn icon(&self) -> RsIcon {
        RsIcons::RECURSIVE_CALL
    }

    pub fn get_line_marker_info(
        &self,
        _db: &RoverDb,
        _element: &SyntaxElement,
    ) -> Option<RsLineMarkerInfo> {
        None
    }

    /// At most one marker per line.
    pub fn collect_slow_line_markers(
        &self,
        db: &RoverDb,
        elements: &[SyntaxElement],
    ) -> Vec<RsLineMarkerInfo> {
        todo!()
    }
}

/// Whether the reference resolves to the function it is contained in.
fn is_recursive(db: &RoverDb, reference: &dyn RsReference) -> bool {
    todo!()
}
