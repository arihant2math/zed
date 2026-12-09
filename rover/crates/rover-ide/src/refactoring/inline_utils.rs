//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/inlineUtils.kt

use rover_core::psi::element::{AnyRsElement, AnyRsNamedElement};
use rover_core::resolve::ref_::RsReference;

/// The behaviour shared by the dialogs of the inline refactorings: they are invoked on the
/// declaration `element` or on the reference `ref_element` to it, and never offer to inline
/// only the declaration itself.
pub trait RsInlineDialog {
    fn element(&self) -> &AnyRsNamedElement;

    fn ref_element(&self) -> Option<&dyn RsReference>;

    /// `has 1 occurrence`, `has 3 occurrences`, or empty if the count is unknown (negative).
    fn get_occurrences_text(&self, occurrences: i32) -> String {
        match occurrences {
            ..0 => String::new(),
            1 => "has 1 occurrence".to_owned(),
            _ => format!("has {occurrences} occurrences"),
        }
    }

    fn is_inline_this(&self) -> bool {
        false
    }

    fn invoked_on_reference(&self) -> bool {
        self.ref_element().is_some()
    }
}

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
