//! The layout rustfmt gives to imports: the `reorder_imports` and `group_imports` options of
//! `rustfmt.toml`, and the order rustfmt sorts use trees in.

use std::cmp::Ordering;

/// How rustfmt groups the consecutive `use` items of a scope (`group_imports`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum GroupImports {
    /// Keeps the groups separated by blank lines, sorting each of them.
    #[default]
    Preserve,
    /// Three groups: `std`, `core` and `alloc`; other crates; `self`, `super` and `crate`.
    StdExternalCrate,
    /// A single group.
    One,
}

/// The import options of a `rustfmt.toml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RustfmtImportStyle {
    /// Sorts the `use` items of each group.
    pub reorder_imports: bool,
    pub group_imports: GroupImports,
}

impl Default for RustfmtImportStyle {
    fn default() -> RustfmtImportStyle {
        RustfmtImportStyle {
            reorder_imports: true,
            group_imports: GroupImports::Preserve,
        }
    }
}

impl RustfmtImportStyle {
    /// The names of the configuration files of rustfmt, by priority.
    pub const CONFIG_FILES: [&'static str; 2] = ["rustfmt.toml", ".rustfmt.toml"];

    /// The style configured by the text of a `rustfmt.toml`. Missing, unknown or malformed
    /// options keep the defaults of rustfmt.
    pub fn parse(config: &str) -> RustfmtImportStyle {
        let mut style = RustfmtImportStyle::default();
        let Ok(document) = config.parse::<toml_edit::DocumentMut>() else {
            return style;
        };
        if let Some(reorder) = document
            .get("reorder_imports")
            .and_then(|item| item.as_bool())
        {
            style.reorder_imports = reorder;
        }
        if let Some(group) = document.get("group_imports").and_then(|item| item.as_str()) {
            style.group_imports = match group {
                "StdExternalCrate" => GroupImports::StdExternalCrate,
                "One" => GroupImports::One,
                _ => GroupImports::Preserve,
            };
        }
        style
    }
}

/// The group of a use tree with `group_imports = "StdExternalCrate"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ImportGroup {
    Std,
    External,
    Crate,
}

/// A use tree (the text of a use speck) compared like rustfmt sorts use trees.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UseTreeKey {
    segments: Vec<UseSegment>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum UseSegment {
    Self_(Option<String>),
    Super(Option<String>),
    Crate(Option<String>),
    Ident(String, Option<String>),
    Glob,
    List(Vec<UseTreeKey>),
}

impl UseTreeKey {
    /// The key of the use tree `text`, e.g. `std::io::{self, Read}` or `foo::Bar as Baz`.
    pub fn parse(text: &str) -> UseTreeKey {
        let segments = split_top_level(text, "::")
            .into_iter()
            .map(str::trim)
            .filter(|segment| !segment.is_empty())
            .map(UseSegment::parse)
            .collect();
        UseTreeKey { segments }
    }

    pub fn group(&self) -> ImportGroup {
        match self.segments.first() {
            Some(UseSegment::Self_(_) | UseSegment::Super(_) | UseSegment::Crate(_)) => {
                ImportGroup::Crate
            }
            Some(UseSegment::Ident(name, _))
                if matches!(name.as_str(), "std" | "core" | "alloc") =>
            {
                ImportGroup::Std
            }
            _ => ImportGroup::External,
        }
    }
}

impl UseSegment {
    fn parse(text: &str) -> UseSegment {
        if text == "*" {
            return UseSegment::Glob;
        }
        if let Some(list) = text.strip_prefix('{') {
            let list = list.strip_suffix('}').unwrap_or(list);
            return UseSegment::List(
                split_top_level(list, ",")
                    .into_iter()
                    .filter(|tree| !tree.trim().is_empty())
                    .map(UseTreeKey::parse)
                    .collect(),
            );
        }
        let mut words = text.split_whitespace();
        let name = words.next().unwrap_or_default().to_owned();
        let alias = match (words.next(), words.next()) {
            (Some("as"), Some(alias)) => Some(alias.to_owned()),
            _ => None,
        };
        match name.as_str() {
            "self" => UseSegment::Self_(alias),
            "super" => UseSegment::Super(alias),
            "crate" => UseSegment::Crate(alias),
            _ => UseSegment::Ident(name, alias),
        }
    }

    fn rank(&self) -> u8 {
        match self {
            UseSegment::Self_(_) => 0,
            UseSegment::Super(_) => 1,
            UseSegment::Crate(_) => 2,
            UseSegment::Ident(..) => 3,
            UseSegment::Glob => 4,
            UseSegment::List(_) => 5,
        }
    }
}

/// Splits `text` at the occurrences of `separator` outside of braces.
fn split_top_level<'a>(text: &'a str, separator: &str) -> Vec<&'a str> {
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut start = 0;
    let mut index = 0;
    while index < text.len() {
        let rest = &text[index..];
        if rest.starts_with('{') {
            depth += 1;
        } else if rest.starts_with('}') {
            depth = depth.saturating_sub(1);
        } else if depth == 0 && rest.starts_with(separator) {
            parts.push(&text[start..index]);
            index += separator.len();
            start = index;
            continue;
        }
        index += rest.chars().next().map_or(1, char::len_utf8);
    }
    parts.push(&text[start..]);
    parts
}

fn unraw(name: &str) -> &str {
    name.trim_start_matches("r#")
}

fn is_upper_snake_case(name: &str) -> bool {
    name.chars()
        .all(|c| c.is_uppercase() || c == '_' || c.is_numeric())
}

/// `snake_case` < `CamelCase` < `UPPER_SNAKE_CASE`, then by text.
fn compare_idents(a: &str, b: &str) -> Ordering {
    let (a, b) = (unraw(a), unraw(b));
    if a.starts_with(char::is_uppercase) && b.starts_with(char::is_lowercase) {
        return Ordering::Greater;
    }
    if a.starts_with(char::is_lowercase) && b.starts_with(char::is_uppercase) {
        return Ordering::Less;
    }
    match (is_upper_snake_case(a), is_upper_snake_case(b)) {
        (true, false) => Ordering::Greater,
        (false, true) => Ordering::Less,
        _ => a.cmp(b),
    }
}

fn compare_aliases(a: &Option<String>, b: &Option<String>) -> Ordering {
    match (a, b) {
        (Some(a), Some(b)) => unraw(a).cmp(unraw(b)),
        _ => a.is_some().cmp(&b.is_some()),
    }
}

impl Ord for UseSegment {
    fn cmp(&self, other: &UseSegment) -> Ordering {
        match (self, other) {
            (UseSegment::Self_(a), UseSegment::Self_(b))
            | (UseSegment::Super(a), UseSegment::Super(b))
            | (UseSegment::Crate(a), UseSegment::Crate(b)) => compare_aliases(a, b),
            (UseSegment::Ident(a, alias_a), UseSegment::Ident(b, alias_b)) => {
                compare_idents(a, b).then_with(|| compare_aliases(alias_a, alias_b))
            }
            (UseSegment::List(a), UseSegment::List(b)) => a.cmp(b),
            _ => self.rank().cmp(&other.rank()),
        }
    }
}

impl PartialOrd for UseSegment {
    fn partial_cmp(&self, other: &UseSegment) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for UseTreeKey {
    fn cmp(&self, other: &UseTreeKey) -> Ordering {
        self.segments.cmp(&other.segments)
    }
}

impl PartialOrd for UseTreeKey {
    fn partial_cmp(&self, other: &UseTreeKey) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sorted(trees: &[&str]) -> Vec<String> {
        let mut trees: Vec<&str> = trees.to_vec();
        trees.sort_by_key(|tree| UseTreeKey::parse(tree));
        trees.into_iter().map(str::to_owned).collect()
    }

    #[test]
    fn parses_the_import_options() {
        assert_eq!(RustfmtImportStyle::parse(""), RustfmtImportStyle::default());
        assert_eq!(
            RustfmtImportStyle::parse(
                "edition = \"2021\"\ngroup_imports = \"StdExternalCrate\"\nreorder_imports = false\n"
            ),
            RustfmtImportStyle {
                reorder_imports: false,
                group_imports: GroupImports::StdExternalCrate,
            }
        );
        assert_eq!(
            RustfmtImportStyle::parse("group_imports = \"One\"").group_imports,
            GroupImports::One
        );
        assert_eq!(
            RustfmtImportStyle::parse("group_imports = [").group_imports,
            GroupImports::Preserve
        );
    }

    #[test]
    fn sorts_like_rustfmt() {
        assert_eq!(
            sorted(&[
                "std::io::Result",
                "crate::App",
                "self::inner::X",
                "std::collections::HashMap",
                "super::Y",
                "a::*",
                "a::B",
                "a::b",
                "a::{c, d}",
                "a::CONST",
            ]),
            [
                "self::inner::X",
                "super::Y",
                "crate::App",
                "a::b",
                "a::B",
                "a::CONST",
                "a::*",
                "a::{c, d}",
                "std::collections::HashMap",
                "std::io::Result",
            ]
        );
        assert_eq!(
            sorted(&["a::B as C", "a::B", "a"]),
            ["a", "a::B", "a::B as C"]
        );
    }

    #[test]
    fn groups_std_external_and_local_crates() {
        let group = |tree: &str| UseTreeKey::parse(tree).group();
        assert_eq!(group("std::io"), ImportGroup::Std);
        assert_eq!(group("::core::mem"), ImportGroup::Std);
        assert_eq!(group("alloc::vec::Vec"), ImportGroup::Std);
        assert_eq!(group("serde::Serialize"), ImportGroup::External);
        assert_eq!(group("crate::App"), ImportGroup::Crate);
        assert_eq!(group("super::*"), ImportGroup::Crate);
        assert_eq!(group("self::{a, b}"), ImportGroup::Crate);
    }
}
