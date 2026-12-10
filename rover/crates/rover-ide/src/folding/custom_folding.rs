//! Custom folding regions delimited by marker comments, IntelliJ's `CustomFoldingBuilder` with the
//! `NetBeansCustomFoldingProvider` and `VisualStudioCustomFoldingProvider`.

use std::sync::LazyLock;

use regex::Regex;
use rover_base::text::TextRange;
use rover_syntax::red::{SyntaxElement, SyntaxNode, SyntaxToken};
use rover_syntax::token_type::RS_COMMENTS;

/// `custom.folding.max.lookup.depth`.
const MAX_LOOKUP_DEPTH: u32 = 50;

/// Java's `\s`.
const WS: &str = r"[ \t\n\x0B\x0C\r]";
/// Java's `.` without `DOTALL`.
const ANY: &str = r"[^\n\r\x{85}\x{2028}\x{2029}]";

fn regex(pattern: &str) -> Regex {
    Regex::new(&pattern.replace("{WS}", WS).replace("{ANY}", ANY))
        .expect("invariant: a valid custom folding regex")
}

static VS_START: LazyLock<Regex> = LazyLock::new(|| regex(r"^[/*#-]*{WS}*region{ANY}*$"));
static VS_END: LazyLock<Regex> = LazyLock::new(|| regex(r"^[/*#-]*{WS}*endregion{ANY}*$"));
static VS_PLACEHOLDER: LazyLock<Regex> = LazyLock::new(|| regex(r"[/*#-]*{WS}*region({ANY}*)"));
static NB_PLACEHOLDER: LazyLock<Regex> =
    LazyLock::new(|| regex(r#"{ANY}*desc{WS}*={WS}*"([^"]*)"{ANY}*"#));
static NB_COLLAPSED: LazyLock<Regex> =
    LazyLock::new(|| regex(r#"^{ANY}*defaultstate{WS}*={WS}*"collapsed"{ANY}*$"#));

/// A syntax of custom folding marker comments, IntelliJ's `CustomFoldingProvider`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CustomFoldingProvider {
    /// `// <editor-fold desc="...">` ... `// </editor-fold>`
    NetBeans,
    /// `// region ...` ... `// endregion`
    VisualStudio,
}

impl CustomFoldingProvider {
    /// The registered providers in the order of `customFoldingProvider` extensions.
    pub const ALL: [CustomFoldingProvider; 2] = [
        CustomFoldingProvider::NetBeans,
        CustomFoldingProvider::VisualStudio,
    ];

    pub fn is_custom_region_start(self, text: &str) -> bool {
        match self {
            CustomFoldingProvider::NetBeans => text.contains("<editor-fold"),
            CustomFoldingProvider::VisualStudio => {
                text.contains("region") && VS_START.is_match(text)
            }
        }
    }

    pub fn is_custom_region_end(self, text: &str) -> bool {
        match self {
            CustomFoldingProvider::NetBeans => text.contains("</editor-fold"),
            CustomFoldingProvider::VisualStudio => {
                text.contains("endregion") && VS_END.is_match(text)
            }
        }
    }

    pub fn placeholder_text(self, text: &str) -> String {
        let result = match self {
            CustomFoldingProvider::NetBeans => {
                NB_PLACEHOLDER.replacen(text, 1, "$1").trim().to_owned()
            }
            CustomFoldingProvider::VisualStudio => {
                let after_marker = VS_PLACEHOLDER.replacen(text, 1, "$1");
                if text.starts_with("/*") {
                    after_marker
                        .strip_suffix("*/")
                        .unwrap_or(&after_marker)
                        .trim()
                        .to_owned()
                } else {
                    after_marker.trim().to_owned()
                }
            }
        };
        if result.is_empty() {
            "...".to_owned()
        } else {
            result
        }
    }

    pub fn is_collapsed_by_default(
        self,
        text: &str,
        collapse_custom_folding_regions: bool,
    ) -> bool {
        collapse_custom_folding_regions
            || (self == CustomFoldingProvider::NetBeans && NB_COLLAPSED.is_match(text))
    }
}

/// The custom folding part of a folding builder. The provider of the first marker comment met is
/// used for the whole file.
#[derive(Debug, Default)]
pub struct CustomFoldingBuilder {
    default_provider: Option<CustomFoldingProvider>,
}

impl CustomFoldingBuilder {
    pub fn new() -> CustomFoldingBuilder {
        CustomFoldingBuilder::default()
    }

    /// The custom regions of `root`, each with the comment that starts it. Markers are paired
    /// within the nearest enclosing node accepted by `is_custom_folding_root`.
    pub fn build_custom_regions(
        &mut self,
        root: &SyntaxNode,
        is_custom_folding_root: impl Fn(&SyntaxElement) -> bool,
    ) -> Vec<(SyntaxToken, TextRange)> {
        self.default_provider = None;
        let mut regions = Vec::new();
        let mut stack = Vec::new();
        self.add_custom_folding_regions_recursively(
            &mut stack,
            &SyntaxElement::from(root.clone()),
            &is_custom_folding_root,
            &mut regions,
            0,
        );
        regions
    }

    fn add_custom_folding_regions_recursively(
        &mut self,
        folding_stack: &mut Vec<SyntaxToken>,
        element: &SyntaxElement,
        is_custom_folding_root: &impl Fn(&SyntaxElement) -> bool,
        regions: &mut Vec<(SyntaxToken, TextRange)>,
        depth: u32,
    ) {
        let SyntaxElement::Node(node) = element else {
            return;
        };
        let mut local_stack = Vec::new();
        let stack = if is_custom_folding_root(element) {
            &mut local_stack
        } else {
            folding_stack
        };
        for child in node.children_with_tokens() {
            if self.is_custom_region_start(&child) {
                if let SyntaxElement::Token(token) = child {
                    stack.push(token);
                }
            } else if self.is_custom_region_end(&child) {
                if let Some(start) = stack.pop() {
                    let range =
                        TextRange::new(start.text_range().start(), child.text_range().end());
                    regions.push((start, range));
                }
            } else if depth < MAX_LOOKUP_DEPTH {
                self.add_custom_folding_regions_recursively(
                    stack,
                    &child,
                    is_custom_folding_root,
                    regions,
                    depth + 1,
                );
            }
        }
    }

    /// The placeholder of a custom region started by `element`, if it starts one.
    pub fn custom_placeholder_text(&mut self, element: &SyntaxElement) -> Option<String> {
        let text = custom_folding_candidate_text(element)?;
        let provider = self.default_provider(text)?;
        provider
            .is_custom_region_start(text)
            .then(|| provider.placeholder_text(text))
    }

    /// Whether the custom region started by `element` is collapsed by default, or `None` if
    /// `element` doesn't start a custom region.
    pub fn custom_region_collapsed_by_default(
        &mut self,
        element: &SyntaxElement,
        collapse_custom_folding_regions: bool,
    ) -> Option<bool> {
        if !self.is_custom_region_start(element) {
            return None;
        }
        let text = custom_folding_candidate_text(element)?;
        Some(self.default_provider(text).is_some_and(|provider| {
            provider.is_collapsed_by_default(text, collapse_custom_folding_regions)
        }))
    }

    pub fn is_custom_region_start(&mut self, element: &SyntaxElement) -> bool {
        custom_folding_candidate_text(element).is_some_and(|text| {
            self.default_provider(text)
                .is_some_and(|provider| provider.is_custom_region_start(text))
        })
    }

    pub fn is_custom_region_end(&mut self, element: &SyntaxElement) -> bool {
        custom_folding_candidate_text(element).is_some_and(|text| {
            self.default_provider(text)
                .is_some_and(|provider| provider.is_custom_region_end(text))
        })
    }

    fn default_provider(&mut self, text: &str) -> Option<CustomFoldingProvider> {
        if self.default_provider.is_none() {
            self.default_provider = CustomFoldingProvider::ALL
                .into_iter()
                .filter(|provider| {
                    provider.is_custom_region_start(text) || provider.is_custom_region_end(text)
                })
                .last();
        }
        self.default_provider
    }
}

fn custom_folding_candidate_text(element: &SyntaxElement) -> Option<&str> {
    match element {
        SyntaxElement::Token(token) if RS_COMMENTS.contains(token.kind()) => Some(token.text()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::CustomFoldingProvider::{NetBeans, VisualStudio};

    #[test]
    fn visual_studio_markers() {
        assert!(VisualStudio.is_custom_region_start("//region custom text"));
        assert!(VisualStudio.is_custom_region_start("// region"));
        assert!(!VisualStudio.is_custom_region_start("// a region"));
        assert!(VisualStudio.is_custom_region_end("//endregion"));
        assert!(!VisualStudio.is_custom_region_start("//endregion"));
        assert_eq!(
            VisualStudio.placeholder_text("//region custom text"),
            "custom text"
        );
        assert_eq!(VisualStudio.placeholder_text("/* region foo */"), "foo");
        assert_eq!(VisualStudio.placeholder_text("//region"), "...");
    }

    #[test]
    fn net_beans_markers() {
        let start = r#"// <editor-fold desc="Foo" defaultstate="collapsed">"#;
        assert!(NetBeans.is_custom_region_start(start));
        assert!(NetBeans.is_custom_region_end("// </editor-fold>"));
        assert_eq!(NetBeans.placeholder_text(start), "Foo");
        assert!(NetBeans.is_collapsed_by_default(start, false));
        assert!(!NetBeans.is_collapsed_by_default("// <editor-fold>", false));
    }
}
