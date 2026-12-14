//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/sort/RsCompletionWeighers.kt

use std::sync::LazyLock;

use crate::completion::rs_lookup_element::{RsLookupElement, RsLookupElementProperties};
use crate::completion::sort::rs_completion_weigher::{RsCompletionWeigher, RsCompletionWeight};
use crate::framework::completion::LookupElement;

/// An entry of [`RS_COMPLETION_WEIGHERS`].
pub enum RsCompletionWeigherEntry {
    /// The id of a weigher provided by the platform (e.g. `"priority"` or `"prefix"`).
    Platform(&'static str),
    Weigher(Box<dyn RsCompletionWeigher>),
}

/// A list of weighers that sort completion variants in the Rust plugin.
///
/// Our weighers can be inserted after a specific platform weigher (e.g. "priority" or "prefix").
/// Values returned from these weighers are automatically used as "element features" in
/// ML-Assisted Completion (identified by [`RsCompletionWeigher::id`]).
///
/// This list must not be changed within a major release because it breaks the
/// "Machine Learning-Assisted Completion" model. The "change" is understood as adding or removing
/// weighers, or changing their ID.
pub static RS_COMPLETION_WEIGHERS: LazyLock<Vec<RsCompletionWeigherEntry>> = LazyLock::new(|| {
    use RsCompletionWeigherEntry::{Platform, Weigher};

    vec![
        // Based on the value passed via `LookupElement::with_priority`. Unused in our case.
        Platform("priority"),
        Weigher(prefer_true(
            |p| p.is_full_line_completion,
            "rust-impl-member-full-line-completion",
        )),
        Weigher(prefer_upper_variant(
            |p| p.keyword_kind as usize,
            "rust-prefer-keywords",
        )),
        Weigher(prefer_true(
            |p| p.is_self_type_compatible,
            "rust-prefer-compatible-self-type",
        )),
        Weigher(prefer_true(
            |p| p.is_return_type_conforms_to_expected_type,
            "rust-prefer-matching-expected-type",
        )),
        Weigher(prefer_true(|p| p.is_local, "rust-prefer-locals")),
        Weigher(prefer_upper_variant(
            |p| p.element_kind as usize,
            "rust-prefer-by-kind",
        )),
        // `S::new()`, `S::default()`: what is completed after a type path most of the time.
        Weigher(prefer_upper_variant(
            |p| p.constructor_kind as usize,
            "rust-prefer-constructors",
        )),
        Weigher(prefer_true(
            |p| p.is_inherent_impl_member,
            "rust-prefer-inherent-impl-member",
        )),
        // Checks prefix matching.
        Platform("prefix"),
        // Bubbles up the most frequently used items.
        Platform("stats"),
        // Puts closer elements above more distant ones (relative to the location where completion
        // is invoked).
        Platform("proximity"),
    ]
});

type P = RsLookupElementProperties;

struct PreferTrue {
    property: fn(&P) -> bool,
    id: &'static str,
}

impl RsCompletionWeigher for PreferTrue {
    fn weigh(&self, element: &LookupElement) -> RsCompletionWeight {
        let weight = match RsLookupElement::props_of(element) {
            Some(props) => !(self.property)(&props),
            None => true,
        };
        RsCompletionWeight::Bool(weight)
    }

    fn id(&self) -> &str {
        self.id
    }
}

struct PreferUpperVariant {
    ordinal: fn(&P) -> usize,
    id: &'static str,
}

impl RsCompletionWeigher for PreferUpperVariant {
    fn weigh(&self, element: &LookupElement) -> RsCompletionWeight {
        let weight = match RsLookupElement::props_of(element) {
            Some(props) => i32::try_from((self.ordinal)(&props)).unwrap_or(i32::MAX),
            None => i32::MAX,
        };
        RsCompletionWeight::Int(weight)
    }

    fn id(&self) -> &str {
        self.id
    }
}

fn prefer_true(property: fn(&P) -> bool, id: &'static str) -> Box<dyn RsCompletionWeigher> {
    Box::new(PreferTrue { property, id })
}

fn prefer_upper_variant(
    ordinal: fn(&P) -> usize,
    id: &'static str,
) -> Box<dyn RsCompletionWeigher> {
    Box::new(PreferUpperVariant { ordinal, id })
}
