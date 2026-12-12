//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/inlineUtils.kt

use rover_core::psi::element::AnyRsElement;

/// Describes the usages an inline refactoring processes, IntelliJ's `UsageViewDescriptor`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsInlineUsageViewDescriptor {
    pub element: AnyRsElement,
    pub header: String,
}

impl RsInlineUsageViewDescriptor {
    pub fn new(element: AnyRsElement, header: impl Into<String>) -> RsInlineUsageViewDescriptor {
        RsInlineUsageViewDescriptor {
            element,
            header: header.into(),
        }
    }

    /// The header of the usages found in comments, strings and non-code files.
    pub fn get_comment_references_text(&self, usages_count: usize, files_count: usize) -> String {
        format!(
            "Occurrences found in comments, strings and non-code files {}",
            usage_count_text("occurrence", usages_count, files_count)
        )
    }

    /// The header of the invocations to be inlined.
    pub fn get_code_references_text(&self, usages_count: usize, files_count: usize) -> String {
        format!(
            "Invocations to be inlined {}",
            usage_count_text("reference", usages_count, files_count)
        )
    }

    pub fn get_elements(&self) -> Vec<AnyRsElement> {
        vec![self.element.clone()]
    }

    pub fn get_processed_elements_header(&self) -> &str {
        &self.header
    }
}

/// `3 references in 2 files`, `1 occurrence in 1 file`.
fn usage_count_text(noun: &str, usages_count: usize, files_count: usize) -> String {
    format!(
        "{} in {}",
        count_text(noun, usages_count),
        count_text("file", files_count)
    )
}

fn count_text(noun: &str, count: usize) -> String {
    match count {
        1 => format!("1 {noun}"),
        _ => format!("{count} {noun}s"),
    }
}
