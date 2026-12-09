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
        let mut function = function.to_owned();
        while function.ends_with("::{{closure}}") {
            if let Some(index) = function.rfind("::") {
                function.truncate(index);
            }
        }
        while let Some(range) = find_angle_brackets(&function) {
            let (first, last) = (*range.start(), *range.end());
            match function[first + 1..].find("::").map(|it| it + first + 1) {
                Some(index) if index <= last => {
                    function.remove(last);
                    function.remove(first);
                }
                _ => {
                    function.replace_range(range, "");
                }
            }
        }
        function
    }
}

/// Finds the byte range of the first matching angle brackets within the string.
fn find_angle_brackets(s: &str) -> Option<RangeInclusive<usize>> {
    let mut start = None;
    let mut counter = 0i32;
    for (index, char) in s.char_indices() {
        match char {
            '<' => {
                start.get_or_insert(index);
                counter += 1;
            }
            '>' => counter -= 1,
            _ => continue,
        }
        if counter == 0 {
            return start.map(|start| start..=index);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::FilterUtils;

    #[test]
    fn normalizes_function_paths() {
        let normalize = FilterUtils::normalize_function_path;
        assert_eq!(
            normalize("<core::option::Option<T>>::unwrap"),
            "core::option::Option::unwrap"
        );
        assert_eq!(
            normalize("std::panicking::default_hook::{{closure}}"),
            "std::panicking::default_hook"
        );
        assert_eq!(
            normalize("<alloc::vec::Vec<T> as core::ops::Drop>::drop"),
            "alloc::vec::Vec as core::ops::Drop::drop"
        );
    }
}
