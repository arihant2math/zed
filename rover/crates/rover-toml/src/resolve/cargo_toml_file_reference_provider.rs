//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/resolve/CargoTomlFileReferenceProvider.kt

use std::sync::Arc;

use rover_base::text::{TextRange, TextSize};
use rover_base::vfs::VfsPath;
use rover_core::lang_core::DbPsiPattern;
use rover_core::psi::rs_file::is_rust_file;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::pattern::or;
use rover_syntax::red::SyntaxNode;
use rover_syntax::toml_syntax::{
    AnyTomlHeaderOwner, TomlHeaderOwner, TomlKeyValue, TomlLiteral, TomlLiteralKind,
};
use smol_str::SmolStr;

use crate::resolve::cargo_toml_feature_dependency_reference_provider::literal_value_range;
use crate::toml::cargo_toml_psi_pattern::CargoTomlPsiPattern;
use crate::toml::util::UtilTomlKeyExt;

const TARGET_TABLE_NAMES: &[&str] = &["lib", "bin", "test", "bench", "example"];
const KEYS_SUPPORTING_GLOB: &[&str] = &["members", "default-members"];

/// Provides file references for the path-like string values of a `Cargo.toml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CargoTomlFileReferenceProvider {
    pattern_type: PathPatternType,
}

impl CargoTomlFileReferenceProvider {
    pub fn new(pattern_type: PathPatternType) -> CargoTomlFileReferenceProvider {
        CargoTomlFileReferenceProvider { pattern_type }
    }

    pub fn pattern_type(&self) -> PathPatternType {
        self.pattern_type
    }

    pub fn get_references_by_element(
        &self,
        db: &RoverDb,
        element: &SyntaxNode,
    ) -> Vec<CargoTomlFileReference> {
        let Some(literal) = TomlLiteral::cast(element.clone()) else {
            return Vec::new();
        };
        let Some(TomlLiteralKind::String(_)) = literal.kind() else {
            return Vec::new();
        };

        let (complete_dirs, complete_rust_files) = match self.pattern_type {
            PathPatternType::Workspace => (true, false),
            PathPatternType::General => {
                let table = element
                    .ancestors()
                    .skip(1)
                    .find_map(AnyTomlHeaderOwner::cast);
                let complete_rust_files = table
                    .and_then(|table| table.header())
                    .and_then(|header| header.key())
                    .is_some_and(|key| TARGET_TABLE_NAMES.contains(&key.string_value().as_str()));
                (true, complete_rust_files)
            }
            PathPatternType::Build => (false, true),
        };

        let ignore_globs = self.pattern_type == PathPatternType::Workspace
            && element
                .ancestors()
                .skip(1)
                .find_map(TomlKeyValue::cast)
                .and_then(|key_value| key_value.key())
                .and_then(|key| key.segments().next())
                .and_then(|segment| segment.name())
                .is_some_and(|name| KEYS_SUPPORTING_GLOB.contains(&name.as_str()));

        let reference_set = if ignore_globs {
            CargoTomlFileReferenceSet::glob_ignoring(literal, complete_dirs, complete_rust_files)
        } else {
            CargoTomlFileReferenceSet::new(literal, complete_dirs, complete_rust_files)
        };
        Arc::new(reference_set).all_references(db)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PathPatternType {
    General,
    Workspace,
    Build,
}

impl PathPatternType {
    pub const VALUES: [PathPatternType; 3] = [
        PathPatternType::General,
        PathPatternType::Workspace,
        PathPatternType::Build,
    ];

    pub fn pattern(self) -> DbPsiPattern {
        match self {
            PathPatternType::General => CargoTomlPsiPattern::path(),
            PathPatternType::Workspace => or_db([
                CargoTomlPsiPattern::workspace_path(),
                CargoTomlPsiPattern::package_workspace_path(),
            ]),
            PathPatternType::Build => CargoTomlPsiPattern::build_path(),
        }
    }
}

fn or_db<const N: usize>(patterns: [DbPsiPattern; N]) -> DbPsiPattern {
    let syntactic = or(patterns.iter().map(|pattern| pattern.pattern().clone()));
    DbPsiPattern::new(syntactic, "or", move |db, element, context| {
        patterns
            .iter()
            .any(|pattern| pattern.accepts_in(db, element, context))
    })
}

/// A reference of a segment of a path in a string literal to a file or a directory.
#[derive(Debug, Clone)]
pub struct CargoTomlFileReference {
    set: Arc<CargoTomlFileReferenceSet>,
    /// The position of the segment in the path.
    pub index: usize,
    pub range_in_element: TextRange,
    pub text: SmolStr,
}

impl CargoTomlFileReference {
    pub fn element(&self) -> &TomlLiteral {
        self.set.element()
    }

    pub fn file_reference_set(&self) -> &Arc<CargoTomlFileReferenceSet> {
        &self.set
    }

    /// The files and directories the segment resolves to, relative to the resolve results of
    /// the previous segment or to the default contexts of the set for the first segment.
    pub fn multi_resolve(&self, db: &RoverDb) -> Vec<VfsPath> {
        let contexts = self.contexts(db);
        self.resolve_in_contexts(db, &contexts)
    }

    pub fn resolve(&self, db: &RoverDb) -> Option<VfsPath> {
        let mut resolved = self.multi_resolve(db);
        if resolved.len() == 1 {
            resolved.pop()
        } else {
            None
        }
    }

    /// The files and directories accepted by the completion filter of the set that can be
    /// inserted for the segment.
    pub fn variants(&self, db: &RoverDb) -> Vec<VfsPath> {
        if self.text == "/" {
            return Vec::new();
        }
        let mut variants: Vec<VfsPath> = Vec::new();
        for context in self.contexts(db) {
            for child in children(db, &context) {
                if self.set.reference_completion_filter(db, &child)
                    && !variants.iter().any(|it| it.name() == child.name())
                {
                    variants.push(child);
                }
            }
        }
        variants
    }

    /// The items the segment is resolved relative to: the results of the previous segment, or
    /// the default contexts of the set for the first one.
    fn contexts(&self, db: &RoverDb) -> Vec<VfsPath> {
        let mut contexts = self.set.default_contexts(db);
        if self.index > 0 {
            for reference in self.set.all_references(db).iter().take(self.index) {
                contexts = reference.resolve_in_contexts(db, &contexts);
            }
        }
        contexts
    }

    fn resolve_in_contexts(&self, db: &RoverDb, contexts: &[VfsPath]) -> Vec<VfsPath> {
        if self.text.is_empty() && self.index == 0 {
            return self.set.containing_file_path(db).into_iter().collect();
        }
        let mut result = Vec::new();
        for context in contexts {
            self.resolve_in_context(db, &self.text, context, &mut result);
        }
        let mut unique = Vec::with_capacity(result.len());
        for item in result {
            if !unique.contains(&item) {
                unique.push(item);
            }
        }
        unique
    }

    fn resolve_in_context(
        &self,
        db: &RoverDb,
        text: &str,
        context: &VfsPath,
        result: &mut Vec<VfsPath>,
    ) {
        if text == "." || text == "/" {
            result.push(context.clone());
        } else if text == ".." {
            result.extend(context.parent());
        } else if let Some(separator_index) = text.find('/') {
            let mut resolved_contexts = Vec::new();
            if separator_index == 0 && item_name(context) == "/" {
                resolved_contexts.push(context.clone());
            } else {
                self.resolve_in_context(
                    db,
                    &text[..separator_index],
                    context,
                    &mut resolved_contexts,
                );
            }
            let rest_of_text = &text[separator_index + 1..];
            for item in &resolved_contexts {
                self.resolve_in_context(db, rest_of_text, item, result);
            }
        } else {
            let decoded = decode(text);
            let names_match = |name: &str| decoded.to_lowercase() == name.to_lowercase();
            if context.parent().is_none() && names_match(item_name(context)) {
                result.push(context.clone());
                return;
            }
            result.extend(
                children(db, context)
                    .into_iter()
                    .filter(|child| names_match(child.name())),
            );
        }
    }
}

/// The name of a file system item, `/` for the root.
fn item_name(item: &VfsPath) -> &str {
    match item.name() {
        "" => item.as_str(),
        name => name,
    }
}

/// Strips the HTTP GET parameters of a path segment.
fn decode(text: &str) -> &str {
    text.rfind('?').map_or(text, |index| &text[..index])
}

fn children(db: &RoverDb, directory: &VfsPath) -> Vec<VfsPath> {
    db.vfs()
        .find_file(directory)
        .map(|directory| {
            directory
                .children()
                .into_iter()
                .map(|child| child.path())
                .collect()
        })
        .unwrap_or_default()
}

fn is_directory(db: &RoverDb, path: &VfsPath) -> bool {
    db.vfs()
        .find_file(path)
        .is_some_and(|file| file.is_directory())
}

/// Java's `Character.isWhitespace`.
fn is_java_whitespace(c: char) -> bool {
    (c.is_whitespace() && !matches!(c, '\u{85}' | '\u{a0}' | '\u{2007}' | '\u{202f}'))
        || ('\u{1c}'..='\u{1f}').contains(&c)
}

fn text_range(start: usize, end: usize) -> Option<TextRange> {
    TextRange::try_new(
        TextSize::try_from(start).ok()?,
        TextSize::try_from(end).ok()?,
    )
}

/// The references of the segments of the path in a string literal. If `ignore_globs` is set, the
/// segments starting from the first one containing a glob pattern get no references.
#[derive(Debug, Clone)]
pub struct CargoTomlFileReferenceSet {
    element: TomlLiteral,
    complete_dirs: bool,
    complete_rust_files: bool,
    ignore_globs: bool,
}

impl CargoTomlFileReferenceSet {
    pub fn new(
        element: TomlLiteral,
        complete_dirs: bool,
        complete_rust_files: bool,
    ) -> CargoTomlFileReferenceSet {
        CargoTomlFileReferenceSet {
            element,
            complete_dirs,
            complete_rust_files,
            ignore_globs: false,
        }
    }

    pub fn glob_ignoring(
        element: TomlLiteral,
        complete_dirs: bool,
        complete_rust_files: bool,
    ) -> CargoTomlFileReferenceSet {
        CargoTomlFileReferenceSet {
            ignore_globs: true,
            ..CargoTomlFileReferenceSet::new(element, complete_dirs, complete_rust_files)
        }
    }

    pub fn element(&self) -> &TomlLiteral {
        &self.element
    }

    pub fn complete_dirs(&self) -> bool {
        self.complete_dirs
    }

    pub fn complete_rust_files(&self) -> bool {
        self.complete_rust_files
    }

    pub fn ignore_globs(&self) -> bool {
        self.ignore_globs
    }

    pub fn all_references(self: &Arc<Self>, _db: &RoverDb) -> Vec<CargoTomlFileReference> {
        let text = self.element.syntax().text();
        let value_range = literal_value_range(&self.element);
        let start_in_element = usize::from(value_range.start());
        let decoded = &text[value_range];

        let ws_head: usize = decoded
            .chars()
            .take_while(|&c| is_java_whitespace(c))
            .map(char::len_utf8)
            .sum();
        let ws_tail: usize = decoded
            .chars()
            .rev()
            .take_while(|&c| is_java_whitespace(c))
            .map(char::len_utf8)
            .sum();
        let find_separator = |from: usize| {
            decoded
                .get(from..)
                .and_then(|rest| rest.find('/'))
                .map(|offset| offset + from)
        };

        let mut references = Vec::new();
        let mut glob_pattern_found = false;
        let mut index = 0;
        let mut create = |start: usize, end: usize, text: &str| {
            let Some(range) = text_range(start_in_element + start, start_in_element + end) else {
                tracing::error!("invalid file reference range in {:?}", self.element);
                return;
            };
            if let Some(reference) =
                self.create_file_reference(range, index, text, &mut glob_pattern_found)
            {
                references.push(reference);
            }
            index += 1;
        };

        let first_separator = find_separator(ws_head);
        let first_separator_len = usize::from(first_separator.is_some());
        if let Some(separator) = first_separator
            && decoded.len() == ws_head + first_separator_len + ws_tail
        {
            // the only and leading separator
            create(
                0,
                separator + first_separator_len,
                &decoded[separator..separator + first_separator_len],
            );
        }

        let mut current = Some(if first_separator == Some(ws_head) {
            ws_head + first_separator_len
        } else {
            ws_head
        });
        let mut separator_len = 0;
        while let Some(current_separator) = current {
            let start = current_separator + separator_len;
            let next_separator = find_separator(start);
            let end_trimmed = match next_separator {
                Some(separator) if separator > 0 => separator,
                _ => start.max(decoded.len().saturating_sub(ws_tail)),
            };
            create(start, end_trimmed, &decoded[start..end_trimmed]);
            current = next_separator;
            separator_len = usize::from(next_separator.is_some_and(|separator| separator > 0));
        }
        references
    }

    /// The directories the path is relative to: the directory of the file containing the
    /// literal, or the roots of the project for absolute paths.
    pub fn default_contexts(&self, db: &RoverDb) -> Vec<VfsPath> {
        let Some(file) = self.containing_file_path(db) else {
            return Vec::new();
        };
        if self.is_absolute_path_reference() {
            return Self::absolute_top_level_directories(db, &file);
        }
        file.parent()
            .filter(|parent| is_directory(db, parent))
            .into_iter()
            .collect()
    }

    /// Whether `item` is offered by completion: directories if `complete_dirs` is set and Rust
    /// files if `complete_rust_files` is set.
    pub fn reference_completion_filter(&self, db: &RoverDb, item: &VfsPath) -> bool {
        if is_directory(db, item) {
            self.complete_dirs
        } else {
            self.complete_rust_files && is_rust_file(item)
        }
    }

    fn is_absolute_path_reference(&self) -> bool {
        let text = self.element.syntax().text();
        text[literal_value_range(&self.element)]
            .trim_matches(is_java_whitespace)
            .starts_with('/')
    }

    /// The content roots of the project of `file`: the root of its package and the workspace
    /// root.
    fn absolute_top_level_directories(db: &RoverDb, file: &VfsPath) -> Vec<VfsPath> {
        let Some(cargo_projects) = db.cargo_projects() else {
            return Vec::new();
        };
        let mut roots = Vec::new();
        if let Some(package) = cargo_projects.find_package_for_file(file) {
            roots.push(package.content_root());
        }
        if let Some(root) = cargo_projects
            .find_project_for_file(file)
            .and_then(|project| project.workspace_root_dir())
        {
            roots.push(root);
        }
        let mut result: Vec<VfsPath> = Vec::new();
        for root in roots {
            if is_directory(db, &root) && !result.contains(&root) {
                result.push(root);
            }
        }
        result
    }

    /// The path of the file containing the literal.
    fn containing_file_path(&self, db: &RoverDb) -> Option<VfsPath> {
        db.file_path(self.element.syntax().file_id()?)
    }

    /// Creates the reference of the path segment `text`. Once a glob pattern is found in a
    /// glob-ignoring set, no reference is created for the segment and the following ones.
    pub fn create_file_reference(
        self: &Arc<Self>,
        range: TextRange,
        index: usize,
        text: &str,
        glob_pattern_found: &mut bool,
    ) -> Option<CargoTomlFileReference> {
        if self.ignore_globs {
            if !*glob_pattern_found && is_glob_path_fragment(Some(text)) {
                *glob_pattern_found = true;
            }
            if *glob_pattern_found {
                return None;
            }
        }
        Some(CargoTomlFileReference {
            set: Arc::clone(self),
            index,
            range_in_element: range,
            text: text.into(),
        })
    }
}

fn is_glob_path_fragment(text: Option<&str>) -> bool {
    let Some(text) = text else {
        return false;
    };
    text.contains(['?', '*', '[', ']'])
}

#[cfg(test)]
mod tests {
    use rover_syntax::toml_syntax::TomlPsiFactory;

    use super::*;

    fn segments(path: &str, ignore_globs: bool) -> Vec<(usize, String, String)> {
        let db = RoverDb::new();
        let literal = TomlPsiFactory::create_literal(&format!("\"{path}\"")).unwrap();
        let set = Arc::new(if ignore_globs {
            CargoTomlFileReferenceSet::glob_ignoring(literal.clone(), true, false)
        } else {
            CargoTomlFileReferenceSet::new(literal.clone(), true, false)
        });
        let text = literal.syntax().text();
        set.all_references(&db)
            .into_iter()
            .map(|reference| {
                (
                    reference.index,
                    reference.text.to_string(),
                    text[reference.range_in_element].to_owned(),
                )
            })
            .collect()
    }

    fn expected(segments: &[(&str, &str)]) -> Vec<(usize, String, String)> {
        segments
            .iter()
            .enumerate()
            .map(|(index, &(text, range))| (index, text.to_owned(), range.to_owned()))
            .collect()
    }

    #[test]
    fn splits_path_into_segments() {
        assert_eq!(
            segments("foo/bar/baz.rs", false),
            expected(&[("foo", "foo"), ("bar", "bar"), ("baz.rs", "baz.rs")])
        );
        assert_eq!(
            segments("../foo/", false),
            expected(&[("..", ".."), ("foo", "foo"), ("", "")])
        );
    }

    #[test]
    fn leading_separator() {
        assert_eq!(segments("/", false), expected(&[("/", "/"), ("", "")]));
        assert_eq!(segments("/foo", false), expected(&[("foo", "foo")]));
    }

    #[test]
    fn ignores_globs_from_first_pattern() {
        assert_eq!(
            segments("crates/*/foo", true),
            expected(&[("crates", "crates")])
        );
        assert_eq!(segments("crates/*/foo", false).len(), 3);
    }
}
