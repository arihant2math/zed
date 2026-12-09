//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/utils/import/ImportCandidate.kt

use std::cmp::Ordering;
use std::fmt;
use std::sync::Arc;

use rover_cargo::project::workspace::PackageOrigin;
use rover_cargo::util::rust_crate_util::AutoInjectedCrates;
use rover_syntax::literal::escape_identifier_if_needed;
use smol_str::SmolStr;

use crate::crate_::Crate;
use crate::psi::ext::AnyRsQualifiedNamedElement;

/// How an [`ImportCandidate`] is imported: the path used in the `use` item and whether an
/// `extern crate` item is needed.
#[derive(Debug, Clone)]
pub enum ImportInfo {
    LocalImportInfo(LocalImportInfo),
    ExternCrateImportInfo(ExternCrateImportInfo),
}

impl ImportInfo {
    pub fn use_path(&self) -> &str {
        match self {
            ImportInfo::LocalImportInfo(info) => &info.use_path,
            ImportInfo::ExternCrateImportInfo(info) => &info.use_path,
        }
    }
}

impl From<LocalImportInfo> for ImportInfo {
    fn from(info: LocalImportInfo) -> ImportInfo {
        ImportInfo::LocalImportInfo(info)
    }
}

impl From<ExternCrateImportInfo> for ImportInfo {
    fn from(info: ExternCrateImportInfo) -> ImportInfo {
        ImportInfo::ExternCrateImportInfo(info)
    }
}

/// An import of an item of the current crate.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LocalImportInfo {
    pub use_path: String,
}

impl LocalImportInfo {
    pub fn new(use_path: impl Into<String>) -> LocalImportInfo {
        LocalImportInfo {
            use_path: use_path.into(),
        }
    }
}

/// An import of an item of another crate.
#[derive(Clone)]
pub struct ExternCrateImportInfo {
    pub crate_: Arc<dyn Crate>,
    pub extern_crate_name: SmolStr,
    pub need_insert_extern_crate_item: bool,
    pub use_path: String,
}

impl ExternCrateImportInfo {
    pub fn new(
        crate_: Arc<dyn Crate>,
        extern_crate_name: SmolStr,
        need_insert_extern_crate_item: bool,
        crate_relative_path: &str,
        has_mod_with_same_name_as_extern_crate: bool,
    ) -> ExternCrateImportInfo {
        let absolute_prefix = if has_mod_with_same_name_as_extern_crate {
            "::"
        } else {
            ""
        };
        let use_path = format!(
            "{absolute_prefix}{}::{crate_relative_path}",
            escape_identifier_if_needed(&extern_crate_name)
        );
        ExternCrateImportInfo {
            crate_,
            extern_crate_name,
            need_insert_extern_crate_item,
            use_path,
        }
    }
}

impl fmt::Debug for ExternCrateImportInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ExternCrateImportInfo")
            .field("extern_crate_name", &self.extern_crate_name)
            .field(
                "need_insert_extern_crate_item",
                &self.need_insert_extern_crate_item,
            )
            .field("use_path", &self.use_path)
            .finish_non_exhaustive()
    }
}

/// An item that can be imported, together with the path to import it by.
///
/// Candidates are ordered by usefulness: candidates whose root path resolves come first, then
/// candidates from the workspace, `std`, `core`, other stdlib crates and dependencies, then by
/// use path.
#[derive(Clone)]
pub struct ImportCandidate {
    pub item: AnyRsQualifiedNamedElement,
    /// The first segment is the crate name (can be `crate`), the last one is the item name.
    pub path: Vec<SmolStr>,
    /// The crate of `path[0]`; may differ from the crate containing `item`.
    pub crate_: Arc<dyn Crate>,
    pub info: ImportInfo,
    is_root_path_resolved: bool,
}

impl ImportCandidate {
    pub fn new(
        item: AnyRsQualifiedNamedElement,
        path: Vec<SmolStr>,
        crate_: Arc<dyn Crate>,
        info: ImportInfo,
        is_root_path_resolved: bool,
    ) -> ImportCandidate {
        ImportCandidate {
            item,
            path,
            crate_,
            info,
            is_root_path_resolved,
        }
    }

    pub fn item_name(&self) -> &SmolStr {
        self.path
            .last()
            .expect("invariant: an import path always ends with the item name")
    }
}

impl fmt::Debug for ImportCandidate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ImportCandidate")
            .field("item", &self.item)
            .field("path", &self.path)
            .field("info", &self.info)
            .field("is_root_path_resolved", &self.is_root_path_resolved)
            .finish_non_exhaustive()
    }
}

impl Ord for ImportCandidate {
    fn cmp(&self, other: &ImportCandidate) -> Ordering {
        (!self.is_root_path_resolved)
            .cmp(&!other.is_root_path_resolved)
            .then_with(|| origin_order(&*self.crate_).cmp(&origin_order(&*other.crate_)))
            .then_with(|| self.info.use_path().cmp(other.info.use_path()))
    }
}

impl PartialOrd for ImportCandidate {
    fn partial_cmp(&self, other: &ImportCandidate) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for ImportCandidate {
    fn eq(&self, other: &ImportCandidate) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for ImportCandidate {}

/// Workspace crates first, then `std`, `core`, other stdlib crates, dependencies and stdlib
/// dependencies.
fn origin_order(crate_: &dyn Crate) -> u8 {
    match crate_.origin() {
        PackageOrigin::Workspace => 0,
        PackageOrigin::Stdlib => match crate_.norm_name().as_str() {
            AutoInjectedCrates::STD => 1,
            AutoInjectedCrates::CORE => 2,
            _ => 3,
        },
        PackageOrigin::Dependency => 4,
        PackageOrigin::StdlibDependency => 5,
    }
}
