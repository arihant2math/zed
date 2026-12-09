//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/lineMarkers/RsCrateDocLineMarkerProvider.kt

use rover_base::bundle::RsBundle;
use rover_base::icons::{RsIcon, RsIcons};
use rover_db::RoverDb;
use rover_syntax::red::SyntaxElement;

use crate::line_markers::RsLineMarkerInfo;

/// Provides an external crate imports with gutter icons that open documentation on docs.rs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct RsCrateDocLineMarkerProvider;

impl RsCrateDocLineMarkerProvider {
    pub fn name(&self) -> String {
        RsBundle::message("gutter.rust.open.documentation.name", &[])
    }

    pub fn icon(&self) -> RsIcon {
        RsIcons::DOCS_MARK
    }

    pub fn get_line_marker_info(
        &self,
        db: &RoverDb,
        element: &SyntaxElement,
    ) -> Option<RsLineMarkerInfo> {
        todo!()
    }
}
