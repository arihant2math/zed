//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/utils/import/UseItemWrapper.kt

use std::cmp::Ordering;

use rover_cargo::project::workspace::PackageOrigin;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsUseItem, RsUseSpeck};

use crate::psi::element::PsiNode;
use crate::psi::ext::{RsElementExt, RsPathExt, RsReferenceElement};
use crate::resolve::ref_::RsReference;

/// A `use` item ordered by its group, then by its path:
/// 1. standard library;
/// 2. related third party (extern crates);
/// 3. local: other paths, then `crate::`, `super::` and `self::` paths.
#[derive(Debug, Clone)]
pub struct UseItemWrapper {
    pub use_item: PsiNode<RsUseItem>,
    use_speck_text: Option<String>,
    pub package_group_level: i32,
}

impl UseItemWrapper {
    pub fn new(db: &RoverDb, use_item: PsiNode<RsUseItem>) -> UseItemWrapper {
        let use_speck = use_item.use_speck(db);
        let base_path = use_speck
            .as_ref()
            .and_then(|use_speck| use_speck.path(db))
            .map(|path| path.base_path(db));
        let use_speck_text = use_speck.and_then(|use_speck| path_text_lower(db, &use_speck));
        let package_group_level = match &base_path {
            Some(path) if path.syntax_node(db).self_().is_some() => 6,
            Some(path) if path.syntax_node(db).super_().is_some() => 5,
            Some(path) if path.syntax_node(db).crate_().is_some() => 4,
            _ => {
                let origin = base_path
                    .as_ref()
                    .and_then(|path| path.reference(db))
                    .and_then(|reference| reference.resolve(db))
                    .map(|element| element.containing_crate(db).origin());
                match origin {
                    Some(PackageOrigin::Dependency) => 2,
                    Some(PackageOrigin::Stdlib | PackageOrigin::StdlibDependency) => 1,
                    Some(PackageOrigin::Workspace) | None => 3,
                }
            }
        };
        UseItemWrapper {
            use_item,
            use_speck_text,
            package_group_level,
        }
    }
}

impl Ord for UseItemWrapper {
    fn cmp(&self, other: &UseItemWrapper) -> Ordering {
        self.package_group_level
            .cmp(&other.package_group_level)
            .then_with(|| self.use_speck_text.cmp(&other.use_speck_text))
    }
}

impl PartialOrd for UseItemWrapper {
    fn partial_cmp(&self, other: &UseItemWrapper) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for UseItemWrapper {
    fn eq(&self, other: &UseItemWrapper) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for UseItemWrapper {}

fn path_text_lower(db: &RoverDb, use_speck: &PsiNode<RsUseSpeck>) -> Option<String> {
    use_speck.path(db).map(|path| path.text(db).to_lowercase())
}

/// Orders the specks of a use group: `self` first, then by path.
pub const COMPARATOR_FOR_SPECKS_IN_USE_GROUP: fn(
    &RoverDb,
    &PsiNode<RsUseSpeck>,
    &PsiNode<RsUseSpeck>,
) -> Ordering = compare_specks_in_use_group;

fn compare_specks_in_use_group(
    db: &RoverDb,
    a: &PsiNode<RsUseSpeck>,
    b: &PsiNode<RsUseSpeck>,
) -> Ordering {
    let key = |use_speck: &PsiNode<RsUseSpeck>| {
        let is_not_self = use_speck
            .path(db)
            .is_none_or(|path| path.syntax_node(db).self_().is_none());
        (is_not_self, path_text_lower(db, use_speck))
    };
    key(a).cmp(&key(b))
}
