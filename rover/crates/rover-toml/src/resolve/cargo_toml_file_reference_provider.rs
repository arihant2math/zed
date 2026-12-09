//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/resolve/CargoTomlFileReferenceProvider.kt

use std::sync::Arc;

use rover_base::text::TextRange;
use rover_base::vfs::VfsPath;
use rover_db::RoverDb;
use rover_core::lang_core::DbPsiPattern;
use rover_syntax::pattern::or;
use rover_syntax::red::SyntaxNode;
use rover_syntax::toml_syntax::TomlLiteral;
use smol_str::SmolStr;

use crate::toml::cargo_toml_psi_pattern::CargoTomlPsiPattern;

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
        todo!()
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
        todo!()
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
        todo!()
    }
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

    pub fn all_references(self: &Arc<Self>, db: &RoverDb) -> Vec<CargoTomlFileReference> {
        todo!()
    }

    pub fn default_contexts(&self, db: &RoverDb) -> Vec<VfsPath> {
        todo!()
    }

    /// Whether `item` is offered by completion: directories if `complete_dirs` is set and Rust
    /// files if `complete_rust_files` is set.
    pub fn reference_completion_filter(&self, db: &RoverDb, item: &VfsPath) -> bool {
        todo!()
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
