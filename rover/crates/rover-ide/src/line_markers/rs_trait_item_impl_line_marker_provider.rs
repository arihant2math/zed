//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/lineMarkers/RsTraitItemImplLineMarkerProvider.kt

use rover_base::bundle::RsBundle;
use rover_base::icons::{RsIcon, RsIcons};
use rover_db::RoverDb;
use rover_syntax::red::SyntaxElement;

use crate::framework::LineMarkerInfo;

/// A switchable kind of gutter icon, IntelliJ's `GutterIconDescriptor.Option`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct GutterIconOption {
    pub id: &'static str,
    pub name: String,
    pub icon: RsIcon,
    pub is_enabled: bool,
}

impl GutterIconOption {
    pub fn new(id: &'static str, name: String, icon: RsIcon) -> GutterIconOption {
        GutterIconOption {
            id,
            name,
            icon,
            is_enabled: true,
        }
    }
}

/// Annotates the implementation of a trait members (const, fn, type) with an icon on the gutter.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsTraitItemImplLineMarkerProvider {
    pub implementing_option: GutterIconOption,
    pub overriding_option: GutterIconOption,
}

impl Default for RsTraitItemImplLineMarkerProvider {
    fn default() -> RsTraitItemImplLineMarkerProvider {
        RsTraitItemImplLineMarkerProvider {
            implementing_option: GutterIconOption::new(
                "rust.implementing.item",
                RsBundle::message("gutter.rust.implementing.item", &[]),
                RsIcons::IMPLEMENTING_METHOD,
            ),
            overriding_option: GutterIconOption::new(
                "rust.overriding.item",
                RsBundle::message("gutter.rust.overriding.item", &[]),
                RsIcons::OVERRIDING_METHOD,
            ),
        }
    }
}

impl RsTraitItemImplLineMarkerProvider {
    /// Not empty, since `get_options` returns not empty array: it means the provider is
    /// configurable.
    pub fn name(&self) -> String {
        String::new()
    }

    pub fn get_options(&self) -> [&GutterIconOption; 2] {
        [&self.implementing_option, &self.overriding_option]
    }

    /// The marker of `el` if it implements or overrides an item of a trait, pointing to that
    /// item.
    pub fn collect_navigation_markers(
        &self,
        db: &RoverDb,
        el: &SyntaxElement,
    ) -> Option<LineMarkerInfo> {
        todo!()
    }
}
