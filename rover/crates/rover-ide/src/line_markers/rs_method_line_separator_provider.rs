//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/lineMarkers/RsMethodLineSeparatorProvider.kt

use rover_base::text::TextRange;
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::red::SyntaxElement;

use rover_core::psi::ext::PsiElementSyntaxElementExt;

/// Where a line separator is drawn relative to its anchor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SeparatorPlacement {
    Top,
    Bottom,
}

/// A separator line drawn above or below the line of an element.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LineSeparatorInfo {
    pub range: TextRange,
    pub placement: SeparatorPlacement,
}

/// Draws separators between functions when they are multiline or next to a multiline function.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct RsMethodLineSeparatorProvider {
    /// `DaemonCodeAnalyzerSettings.SHOW_METHOD_SEPARATORS`.
    pub show_method_separators: bool,
}

impl RsMethodLineSeparatorProvider {
    pub fn get_line_marker_info(
        &self,
        _db: &RoverDb,
        element: &SyntaxElement,
    ) -> Option<LineSeparatorInfo> {
        if !self.show_method_separators || !can_have_separator(Some(element)) {
            return None;
        }
        let prev_sibling = element.get_prev_non_comment_sibling();
        if can_have_separator(prev_sibling.as_ref())
            && (wants_separator(Some(element)) || wants_separator(prev_sibling.as_ref()))
        {
            return Some(create_line_separator_by_element(element));
        }
        None
    }
}

fn can_have_separator(element: Option<&SyntaxElement>) -> bool {
    element.is_some_and(|it| it.kind() == SyntaxKind::FUNCTION.raw())
}

fn wants_separator(element: Option<&SyntaxElement>) -> bool {
    element.is_some_and(|it| it.text().contains(['\n', '\r']))
}

fn create_line_separator_by_element(element: &SyntaxElement) -> LineSeparatorInfo {
    let anchor_range = match element {
        SyntaxElement::Node(node) => node
            .first_token()
            .map_or_else(|| node.text_range(), |it| it.text_range()),
        SyntaxElement::Token(token) => token.text_range(),
    };
    LineSeparatorInfo {
        range: anchor_range,
        placement: SeparatorPlacement::Top,
    }
}
