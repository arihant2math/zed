//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/lineMarkers/RsCrateDocLineMarkerProvider.kt

use rover_base::bundle::RsBundle;
use rover_base::icons::{RsIcon, RsIcons};
use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::psi::ext::{RsElementExt, RsNamedElement};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsExternCrateItem;
use rover_syntax::red::SyntaxElement;

use crate::docs::get_external_documentation_base_url;
use crate::framework::GutterIconAlignment;
use crate::line_markers::{GutterIconNavigationHandler, RsLineMarkerInfo, RsLineMarkerInfoUtils};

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
        let parent = PsiNode::<RsNode>::new(RsNode::from(element.parent()?));
        let parent = parent.cast::<RsExternCrateItem>()?;
        let crate_keyword = parent.syntax_node(db).crate_()?;
        if !matches!(element, SyntaxElement::Token(token) if *token == crate_keyword) {
            return None;
        }
        let crate_name = parent.name(db)?;
        let crate_ = parent
            .containing_cargo_package(db)?
            .find_dependency(&crate_name)?;
        let pkg = crate_.pkg();
        pkg.source()?;

        let base_url = get_external_documentation_base_url();
        let url = format!(
            "{base_url}{}/{}/{}",
            pkg.name(),
            pkg.version(),
            crate_.norm_name()
        );

        Some(RsLineMarkerInfoUtils::create(
            element.text_range(),
            self.icon(),
            Some(GutterIconNavigationHandler::OpenUrl(url)),
            GutterIconAlignment::Left,
            || RsBundle::message("gutter.rust.open.documentation.for", &[&pkg.norm_name()]),
        ))
    }
}
