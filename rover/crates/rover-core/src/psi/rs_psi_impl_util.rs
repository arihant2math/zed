//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/RsPsiImplUtil.kt

use rover_base::vfs::VfsPath;
use rover_db::{GlobalSearchScope, RoverDb};

use crate::psi::element::{AnyRsElement, AnyRsMod, AnyRsNamedElement, PsiElement, PsiNode, RsNode};
use crate::psi::ext::RsVisibility;

/// IntelliJ's `LocalSearchScope`: the subtrees of the given elements.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LocalSearchScope {
    pub scope: Vec<PsiNode<RsNode>>,
}

impl LocalSearchScope {
    pub fn new(element: PsiNode<RsNode>) -> LocalSearchScope {
        LocalSearchScope {
            scope: vec![element],
        }
    }
}

/// IntelliJ's `SearchScope`: where to search for usages of an element.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SearchScope {
    Local(LocalSearchScope),
    Global(GlobalSearchScope),
    /// The files of the directory `path`, and of its subdirectories if `with_subdirectories`,
    /// IntelliJ's `GlobalSearchScopes.directoryScope`.
    Directory {
        path: VfsPath,
        with_subdirectories: bool,
    },
    Union(Vec<SearchScope>),
}

/// Implementations of PSI interface methods shared by several elements.
pub struct RsPsiImplUtil;

impl RsPsiImplUtil {
    pub fn crate_relative_path(db: &RoverDb, element: &AnyRsNamedElement) -> Option<String> {
        todo!()
    }

    pub fn mod_crate_relative_path(db: &RoverDb, mod_: &AnyRsMod) -> Option<String> {
        todo!()
    }

    /// The use scope of a type, lifetime or const parameter, or `None` if the default scope
    /// should be used.
    pub fn get_parameter_use_scope(db: &RoverDb, element: &AnyRsElement) -> Option<SearchScope> {
        todo!()
    }

    /// The use scope of a visible (`RsVisible`) declaration, or `None` if the default scope
    /// should be used.
    pub fn get_declaration_use_scope(db: &RoverDb, element: &AnyRsElement) -> Option<SearchScope> {
        RsPsiImplUtil::get_declaration_use_scope_with_restricted_vis(
            db,
            element,
            RsVisibility::Public,
        )
    }

    fn get_declaration_use_scope_with_restricted_vis(
        db: &RoverDb,
        element: &AnyRsElement,
        restricted_vis: RsVisibility,
    ) -> Option<SearchScope> {
        todo!()
    }

    fn get_top_level_declaration_use_scope(
        db: &RoverDb,
        element: &AnyRsElement,
        containing_mod: &AnyRsMod,
        restricted_vis: RsVisibility,
    ) -> Option<SearchScope> {
        todo!()
    }

    /// If `scope` is inside a macro expansion, we can't use it as a local search scope because
    /// elements inside the scope can be referenced from the macro call body via
    /// `RsMacroBodyReferenceDelegateImpl`. We use the macro call as a search scope in this case.
    pub fn local_or_macro_search_scope(db: &RoverDb, scope: &impl PsiElement) -> LocalSearchScope {
        todo!()
    }
}

fn has_child_files(db: &RoverDb, mod_: &AnyRsMod) -> bool {
    todo!()
}
