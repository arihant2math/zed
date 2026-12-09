//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/lineMarkers/RsImplsLineMarkerProvider.kt

use rover_base::bundle::RsBundle;
use rover_base::icons::{RsIcon, RsIcons};
use rover_base::user_data::Key;
use rover_core::psi::element::AnyRsElement;
use rover_db::RoverDb;
use rover_syntax::red::SyntaxElement;

use crate::line_markers::RsLineMarkerInfo;

/// Annotates trait declaration with an icon on the gutter that allows to jump to
/// its implementations.
///
/// See [`crate::navigation::goto::RsImplsSearch`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct RsImplsLineMarkerProvider;

impl RsImplsLineMarkerProvider {
    /// The texts of the implementations rendered by the last click on the icon, for tests.
    pub const RENDERED_IMPLS: Key<Vec<String>> = Key::new("RENDERED_IMPLS");

    pub fn name(&self) -> String {
        RsBundle::message("gutter.rust.implemented.item.name", &[])
    }

    pub fn icon(&self) -> RsIcon {
        RsIcons::IMPLEMENTED
    }

    pub fn get_line_marker_info(
        &self,
        _db: &RoverDb,
        _element: &SyntaxElement,
    ) -> Option<RsLineMarkerInfo> {
        None
    }

    /// Markers for the elements that have implementations. An icon is shown even if there are
    /// none, the targets are calculated by [`RsImplsLineMarkerProvider::impls_query`] only when
    /// the icon is clicked.
    pub fn collect_slow_line_markers(
        &self,
        db: &RoverDb,
        elements: &[SyntaxElement],
    ) -> Vec<RsLineMarkerInfo> {
        todo!()
    }

    /// The implementations of the item `psi` is the identifier of, or `None` if `psi` is not
    /// an identifier of an item that can be implemented.
    pub fn impls_query(db: &RoverDb, psi: &SyntaxElement) -> Option<Vec<AnyRsElement>> {
        todo!()
    }
}
