//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/lineMarkers/RsLineMarkerInfoUtils.kt

use rover_base::icons::RsIcon;
use rover_base::text::TextRange;

use crate::framework::{GutterIconAlignment, LineMarkerInfo};

/// What happens when a gutter icon is clicked, IntelliJ's `GutterIconNavigationHandler`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum GutterIconNavigationHandler {
    /// Opens the URL in the browser.
    OpenUrl(String),
}

/// A gutter icon together with its click handler.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RsLineMarkerInfo {
    pub info: LineMarkerInfo,
    pub nav_handler: Option<GutterIconNavigationHandler>,
}

pub struct RsLineMarkerInfoUtils;

impl RsLineMarkerInfoUtils {
    pub fn create(
        range: TextRange,
        icon: RsIcon,
        nav_handler: Option<GutterIconNavigationHandler>,
        alignment: GutterIconAlignment,
        message_provider: impl FnOnce() -> String,
    ) -> RsLineMarkerInfo {
        RsLineMarkerInfo {
            info: LineMarkerInfo {
                range,
                icon,
                tooltip: Some(message_provider()),
                alignment,
                targets: Vec::new(),
            },
            nav_handler,
        }
    }
}
