//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/move/common/RsMovePathHelper.kt

use rover_core::psi::element::{AnyRsElement, AnyRsMod, PsiNode};
use rover_core::psi::ext::AnyRsQualifiedNamedElement;
use rover_core::psi::rs_code_fragment_factory::RsCodeFragmentFactory;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsPath;

/// Finds the paths to use for an item moved to `mod_`, which have to be computed before the
/// move to check visibility conflicts.
///
/// The candidates are tried in order:
/// 1. the path to a public item of `mod_` (found with `RsImportHelper`), with its last
///    segment replaced by the name of the moved item;
/// 2. the path to `mod_` (found with `RsImportHelper`), with the name of the moved item
///    appended.
///
/// It doesn't work if items of `mod_` are reexported with a glob import and `mod_` has no
/// public items.
pub struct RsMovePathHelper<'db> {
    pub db: &'db RoverDb,
    mod_: AnyRsMod,
    code_fragment_factory: RsCodeFragmentFactory<'db>,
    existing_public_item: Option<AnyRsQualifiedNamedElement>,
}

impl<'db> RsMovePathHelper<'db> {
    pub fn new(db: &'db RoverDb, mod_: AnyRsMod) -> RsMovePathHelper<'db> {
        let existing_public_item = find_existing_public_item(db, &mod_);
        RsMovePathHelper {
            db,
            mod_,
            code_fragment_factory: RsCodeFragmentFactory::new(db),
            existing_public_item,
        }
    }

    /// The path to `element` from `context` once `element` is moved to the module of the
    /// helper.
    pub fn find_path_after_move(
        &self,
        context: &AnyRsElement,
        element: &AnyRsQualifiedNamedElement,
    ) -> Option<PsiNode<RsPath>> {
        todo!()
    }

    fn find_path_after_move_using_other_item_in_mod(
        &self,
        context: &AnyRsElement,
        element_name: &str,
    ) -> Option<PsiNode<RsPath>> {
        todo!()
    }

    fn find_path_after_move_using_mod(
        &self,
        context: &AnyRsElement,
        element_name: &str,
    ) -> Option<PsiNode<RsPath>> {
        todo!()
    }

    /// The crate relative path of `element`, or another path found with `RsImportHelper` if
    /// that one is inaccessible from `context` (e.g. because of reexports).
    fn find_path(
        &self,
        context: &AnyRsElement,
        element: &AnyRsQualifiedNamedElement,
    ) -> Option<String> {
        todo!()
    }

    /// The crate relative path of `element` if it is accessible from `context`.
    fn find_path_simple(
        &self,
        context: &AnyRsElement,
        element: &AnyRsQualifiedNamedElement,
    ) -> Option<String> {
        todo!()
    }
}

/// A named public item of `mod_` that is not reexported by a non-glob public import, since such
/// a reexport can't be used for the moved item. Longer names first, since searching references
/// to uncommon names is faster.
fn find_existing_public_item(db: &RoverDb, mod_: &AnyRsMod) -> Option<AnyRsQualifiedNamedElement> {
    todo!()
}
