//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/utils/import/importUtils.kt

use rover_base::openapiext::Testmark;
use rover_cargo::project::workspace::PackageOrigin;
use rover_cargo::util::AutoInjectedCrates;
use rover_core::crate_::Crate;
use rover_core::import::{ImportCandidate, ImportInfo};
use rover_core::psi::element::{AnyRsMod, PsiNode, RsElement};
use rover_core::psi::ext::RsItemsOwner;
use rover_core::psi::rs_file::Attributes;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsUseItem;
use rover_syntax::syntax_editor::SyntaxEditor;

pub use rover_core::import::IGNORE_PRIVATE_IMPORT_IN_PARENT_MOD;

pub static AUTO_INJECTED_STD_CRATE: Testmark = Testmark::new("AutoInjectedStdCrate");
pub static AUTO_INJECTED_CORE_CRATE: Testmark = Testmark::new("AutoInjectedCoreCrate");
pub static DOCTEST_INJECTION_IMPORT: Testmark = Testmark::new("DoctestInjectionImport");

pub trait ImportUtilsImportCandidateExt {
    /// Inserts a use declaration to the mod where `context` located for importing the selected
    /// candidate.
    fn import(&self, db: &RoverDb, editor: &mut SyntaxEditor, context: &impl RsElement);
}

impl ImportUtilsImportCandidateExt for ImportCandidate {
    fn import(&self, db: &RoverDb, editor: &mut SyntaxEditor, context: &impl RsElement) {
        self.info.import(db, editor, context)
    }
}

pub trait ImportUtilsImportInfoExt {
    /// Inserts a use declaration to the mod where `context` located for importing the item.
    fn import(&self, db: &RoverDb, editor: &mut SyntaxEditor, context: &impl RsElement);

    /// Inserts an `extern crate` item if the crate of importing element differs from the crate
    /// of `context`.
    fn insert_extern_crate_if_needed(
        &self,
        db: &RoverDb,
        editor: &mut SyntaxEditor,
        context: &impl RsElement,
    );
}

impl ImportUtilsImportInfoExt for ImportInfo {
    fn import(&self, db: &RoverDb, editor: &mut SyntaxEditor, context: &impl RsElement) {
        todo!()
    }

    fn insert_extern_crate_if_needed(
        &self,
        db: &RoverDb,
        editor: &mut SyntaxEditor,
        context: &impl RsElement,
    ) {
        todo!()
    }
}

pub trait ImportUtilsRsItemsOwnerExt: RsItemsOwner {
    /// Inserts the `use` item importing `use_path` in the sorted place among the uses of the
    /// owner, grouping it with the other uses of the same parent path.
    fn insert_use_item_string(
        &self,
        db: &RoverDb,
        editor: &mut SyntaxEditor,
        psi_factory: &RsPsiFactory,
        use_path: &str,
    );

    fn insert_use_item_rs_use_item(
        &self,
        db: &RoverDb,
        editor: &mut SyntaxEditor,
        psi_factory: &RsPsiFactory,
        use_item: &PsiNode<RsUseItem>,
    );
}

impl<T: RsItemsOwner + ?Sized> ImportUtilsRsItemsOwnerExt for T {
    fn insert_use_item_string(
        &self,
        db: &RoverDb,
        editor: &mut SyntaxEditor,
        psi_factory: &RsPsiFactory,
        use_path: &str,
    ) {
        todo!()
    }

    fn insert_use_item_rs_use_item(
        &self,
        db: &RoverDb,
        editor: &mut SyntaxEditor,
        psi_factory: &RsPsiFactory,
        use_item: &PsiNode<RsUseItem>,
    ) {
        todo!()
    }
}

pub trait ImportUtilsListExt<T> {
    /// The element with the greatest text offset.
    fn last_element(&self, db: &RoverDb) -> Option<&T>;
}

impl<T: RsElement> ImportUtilsListExt<T> for [T] {
    fn last_element(&self, db: &RoverDb) -> Option<&T> {
        todo!()
    }
}

pub trait ImportUtilsRsElementExt: RsElement {
    /// The attributes of the crate root of the crate the element belongs to that control the
    /// injection of the standard library crates.
    fn stdlib_attributes(&self, db: &RoverDb) -> Attributes;

    /// Create a fake mod that can be used for completion in code fragments to avoid importing
    /// types into the real mod of the element.
    ///
    /// Use this mod as the import context of code fragments.
    fn create_virtual_import_context(&self, db: &RoverDb) -> AnyRsMod;
}

impl<T: RsElement + ?Sized> ImportUtilsRsElementExt for T {
    fn stdlib_attributes(&self, db: &RoverDb) -> Attributes {
        todo!()
    }

    fn create_virtual_import_context(&self, db: &RoverDb) -> AnyRsMod {
        todo!()
    }
}

pub trait ImportUtilsCrateExt {
    fn is_std(&self) -> bool;

    fn is_core(&self) -> bool;
}

impl<T: Crate + ?Sized> ImportUtilsCrateExt for T {
    fn is_std(&self) -> bool {
        self.origin() == PackageOrigin::Stdlib && self.norm_name() == AutoInjectedCrates::STD
    }

    fn is_core(&self) -> bool {
        self.origin() == PackageOrigin::Stdlib && self.norm_name() == AutoInjectedCrates::CORE
    }
}

fn insert_extern_crate_item(
    db: &RoverDb,
    editor: &mut SyntaxEditor,
    crate_root: &AnyRsMod,
    psi_factory: &RsPsiFactory,
    crate_name: &str,
) {
    todo!()
}

fn try_group_with_other_use_items(
    db: &RoverDb,
    editor: &mut SyntaxEditor,
    owner: &impl RsItemsOwner,
    psi_factory: &RsPsiFactory,
    new_use_item: &PsiNode<RsUseItem>,
) -> bool {
    todo!()
}

fn try_group_with(
    db: &RoverDb,
    editor: &mut SyntaxEditor,
    use_item: &PsiNode<RsUseItem>,
    psi_factory: &RsPsiFactory,
    new_parent_path: &[String],
    new_importing_name: &str,
) -> bool {
    todo!()
}

fn try_insert_use_item_at_correct_location(
    db: &RoverDb,
    editor: &mut SyntaxEditor,
    mod_: &impl RsItemsOwner,
    use_item: &PsiNode<RsUseItem>,
) -> bool {
    todo!()
}

fn parent_path(db: &RoverDb, use_item: &PsiNode<RsUseItem>) -> Option<Vec<String>> {
    todo!()
}

fn importing_names(db: &RoverDb, use_item: &PsiNode<RsUseItem>) -> Option<Vec<String>> {
    todo!()
}

fn path_as_list(db: &RoverDb, use_item: &PsiNode<RsUseItem>) -> Option<Vec<String>> {
    todo!()
}
