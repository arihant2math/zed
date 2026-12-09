//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsElement.kt

use std::sync::Arc;

use rover_base::ids::FileId;
use rover_cargo::project::model::CargoProject;
use rover_cargo::project::workspace::{CargoWorkspace, Edition, Package, Target};
use rover_db::{GlobalSearchScope, RoverDb};
use rover_syntax::generated::nodes::RsPatBinding;
use rover_syntax::syntax_editor::SyntaxEditor;
use rustc_hash::{FxHashMap, FxHashSet};

use crate::crate_::CrateRef;
pub use crate::psi::element::{AnyRsElement, RsElement};
use crate::psi::element::{AnyRsMod, FromPsiNode, PsiElement, PsiNode};
use crate::psi::rs_file::RsFile;
use crate::resolve::ref_::RsReference;
use crate::resolve::scope_entry::Namespaces;

pub trait RsElementExt: RsElement {
    /// The crate root module of the crate of the element's file.
    fn crate_root(&self, db: &RoverDb) -> Option<AnyRsMod>;

    fn cargo_project(&self, db: &RoverDb) -> Option<Arc<CargoProject>>;

    fn cargo_workspace(&self, db: &RoverDb) -> Option<CargoWorkspace>;

    fn containing_cargo_target(&self, db: &RoverDb) -> Option<Target> {
        self.containing_crate(db).cargo_target()
    }

    /// The crate of the element's file, a fake invalid crate if the file belongs to no crate.
    fn containing_crate(&self, db: &RoverDb) -> CrateRef;

    fn containing_cargo_package(&self, db: &RoverDb) -> Option<Package>;

    /// The element itself if it is a module, its containing module otherwise.
    fn containing_mod_or_self(&self, db: &RoverDb) -> Option<AnyRsMod>;

    /// Whether the element can be matched by a pattern like a constant: a constant, a static or
    /// a fieldless struct or enum variant.
    fn is_constant_like(&self, db: &RoverDb) -> bool;

    /// Whether the element is inside an `async` block or function.
    fn is_in_async_context(&self, db: &RoverDb) -> bool;

    fn find_dependency_crate_root(&self, db: &RoverDb, dependency_name: &str) -> Option<RsFile>;

    fn find_in_scope(&self, db: &RoverDb, name: &str, ns: Namespaces) -> Option<AnyRsElement>;

    fn get_local_variable_visible_bindings(
        &self,
        db: &RoverDb,
    ) -> FxHashMap<String, PsiNode<RsPatBinding>>;

    fn get_all_visible_bindings(&self, db: &RoverDb) -> FxHashSet<String>;

    /// Deletes the element and a following comma, or a preceding comma if there is no
    /// following one.
    fn delete_with_surrounding_comma(&self, db: &RoverDb, editor: &mut SyntaxEditor);

    /// Deletes the element, the whitespace and comments around it and a surrounding comma.
    fn delete_with_surrounding_comma_and_whitespace(&self, db: &RoverDb, editor: &mut SyntaxEditor);

    /// Like [`RsElementExt::delete_with_surrounding_comma`], but for `+` separators of bounds.
    fn delete_with_surrounding_plus(&self, db: &RoverDb, editor: &mut SyntaxEditor);

    fn delete_with_previous_whitespace(&self, db: &RoverDb, editor: &mut SyntaxEditor);

    fn search_references(
        &self,
        db: &RoverDb,
        scope: Option<GlobalSearchScope>,
    ) -> Vec<Box<dyn RsReference>>;

    /// The references to the element, the references from macro bodies replaced by the
    /// references in the macro expansions.
    fn search_references_after_expansion(&self, db: &RoverDb) -> Vec<Box<dyn RsReference>>;

    /// The references to the element and the `Self` references of the impls of the element.
    fn search_references_with_self(&self, db: &RoverDb) -> Vec<Box<dyn RsReference>>;
}

impl<T: RsElement + ?Sized> RsElementExt for T {
    fn crate_root(&self, db: &RoverDb) -> Option<AnyRsMod> {
        todo!()
    }

    fn cargo_project(&self, db: &RoverDb) -> Option<Arc<CargoProject>> {
        todo!()
    }

    fn cargo_workspace(&self, db: &RoverDb) -> Option<CargoWorkspace> {
        todo!()
    }

    fn containing_crate(&self, db: &RoverDb) -> CrateRef {
        todo!()
    }

    fn containing_cargo_package(&self, db: &RoverDb) -> Option<Package> {
        todo!()
    }

    fn containing_mod_or_self(&self, db: &RoverDb) -> Option<AnyRsMod> {
        AnyRsMod::from_psi_node(self.psi()).or_else(|| self.containing_mod(db))
    }

    fn is_constant_like(&self, db: &RoverDb) -> bool {
        todo!()
    }

    fn is_in_async_context(&self, db: &RoverDb) -> bool {
        todo!()
    }

    fn find_dependency_crate_root(&self, db: &RoverDb, dependency_name: &str) -> Option<RsFile> {
        todo!()
    }

    fn find_in_scope(&self, db: &RoverDb, name: &str, ns: Namespaces) -> Option<AnyRsElement> {
        todo!()
    }

    fn get_local_variable_visible_bindings(
        &self,
        db: &RoverDb,
    ) -> FxHashMap<String, PsiNode<RsPatBinding>> {
        todo!()
    }

    fn get_all_visible_bindings(&self, db: &RoverDb) -> FxHashSet<String> {
        todo!()
    }

    fn delete_with_surrounding_comma(&self, db: &RoverDb, editor: &mut SyntaxEditor) {
        todo!()
    }

    fn delete_with_surrounding_comma_and_whitespace(
        &self,
        db: &RoverDb,
        editor: &mut SyntaxEditor,
    ) {
        todo!()
    }

    fn delete_with_surrounding_plus(&self, db: &RoverDb, editor: &mut SyntaxEditor) {
        todo!()
    }

    fn delete_with_previous_whitespace(&self, db: &RoverDb, editor: &mut SyntaxEditor) {
        todo!()
    }

    fn search_references(
        &self,
        db: &RoverDb,
        scope: Option<GlobalSearchScope>,
    ) -> Vec<Box<dyn RsReference>> {
        todo!()
    }

    fn search_references_after_expansion(&self, db: &RoverDb) -> Vec<Box<dyn RsReference>> {
        todo!()
    }

    fn search_references_with_self(&self, db: &RoverDb) -> Vec<Box<dyn RsReference>> {
        todo!()
    }
}

/// Extensions of elements that need not be Rust elements, like tokens' parents.
pub trait RsElementPsiElementExt: PsiElement {
    /// The edition of the crate of the nearest Rust element among the contexts.
    fn edition(&self, db: &RoverDb) -> Option<Edition>;

    fn is_at_least_edition_2018(&self, db: &RoverDb) -> bool {
        self.is_at_least_edition(db, Edition::Edition2018)
    }

    fn is_at_least_edition_2021(&self, db: &RoverDb) -> bool {
        self.is_at_least_edition(db, Edition::Edition2021)
    }

    fn is_at_least_edition(&self, db: &RoverDb, ed: Edition) -> bool {
        self.edition(db).unwrap_or(Edition::default()) >= ed
    }
}

impl<T: PsiElement + ?Sized> RsElementPsiElementExt for T {
    fn edition(&self, db: &RoverDb) -> Option<Edition> {
        todo!()
    }
}

/// Extensions of files and directories, IntelliJ's `PsiFileSystemItem`.
pub trait RsElementFileIdExt {
    fn find_cargo_project(&self, db: &RoverDb) -> Option<Arc<CargoProject>>;

    fn find_cargo_package(&self, db: &RoverDb) -> Option<Package>;
}

impl RsElementFileIdExt for FileId {
    fn find_cargo_project(&self, db: &RoverDb) -> Option<Arc<CargoProject>> {
        todo!()
    }

    fn find_cargo_package(&self, db: &RoverDb) -> Option<Package> {
        todo!()
    }
}
