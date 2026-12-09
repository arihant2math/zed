//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/runconfig/filters/FilterUtils.kt

use std::ops::RangeInclusive;

#[derive(Debug, Clone, Copy, Default)]
pub struct FilterUtils;

impl FilterUtils {
    /// Normalizes function path:
    /// - Removes angle brackets from the element path, including enclosed contents when necessary.
    /// - Removes closure markers.
    ///
    /// Examples:
    /// - `<core::option::Option<T>>::unwrap` -> `core::option::Option::unwrap`
    /// - `std::panicking::default_hook::{{closure}}` -> `std::panicking::default_hook`
    pub fn normalize_function_path(function: &str) -> String {
        todo!()
    }
}

/// Finds the byte range of the first matching angle brackets within the string.
fn find_angle_brackets(s: &str) -> Option<RangeInclusive<usize>> {
    todo!()
}
