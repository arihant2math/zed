//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/navigation/goto/RsNavigationContributorBase.kt

use rover_core::macros::RsExpandedElementPsiElementExt;
use rover_core::psi::element::{AnyRsNamedElement, FromPsiNode, PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{AnyRsQualifiedNamedElement, PsiElementExt, RsQualifiedNamedElementExt};
use rover_core::resolve::scope::RsWithMacrosScope;
use rover_db::RoverDb;
use rover_db::index::{GlobalSearchScope, StubIndex};
use smol_str::SmolStr;

/// The names and elements "go to class" and "go to symbol" offer, backed by a stub index,
/// IntelliJ's `ChooseByNameContributorEx` and `GotoClassContributor`.
///
/// The processors return `false` to stop the iteration.
pub trait RsNavigationContributorBase {
    /// The index the contributor looks names up in.
    fn index_key(&self) -> StubIndex<SmolStr, RsNode>;

    /// Processes the names of the elements in `scope`, in no particular order.
    fn process_names(
        &self,
        db: &RoverDb,
        scope: &GlobalSearchScope,
        processor: &mut dyn FnMut(&str) -> bool,
    ) {
        db.stub_index_process_keys(&self.index_key(), &with_macros_scope(scope), |name| {
            processor(&name)
        });
    }

    /// Processes the elements named `name` in `scope`, including the ones expanded from macro
    /// calls in `scope`.
    fn process_elements_with_name(
        &self,
        db: &RoverDb,
        name: &str,
        scope: &GlobalSearchScope,
        processor: &mut dyn FnMut(AnyRsNamedElement) -> bool,
    ) {
        let key = SmolStr::new(name);
        let found = db.stub_index_get(&self.index_key(), &key, &with_macros_scope(scope));
        for (file_id, stub_id) in found {
            let Some(tree) = db.file_stub(file_id) else {
                continue;
            };
            let Some(node) = PsiNode::<RsNode>::from_stub_tree(file_id, &tree, stub_id) else {
                continue;
            };
            let Some(element) = AnyRsNamedElement::from_psi_node(node) else {
                continue;
            };
            let expanded_from_outside = element
                .find_macro_call_expanded_from(db)
                .and_then(|call| call.contextual_file(db))
                .and_then(|file| file.original_file(db).psi().file_id())
                .is_some_and(|file_id| !scope.contains(file_id, db.source_root(file_id)));
            if !expanded_from_outside && !processor(element) {
                return;
            }
        }
    }

    fn get_qualified_name(&self, db: &RoverDb, item: &AnyRsNamedElement) -> Option<String> {
        AnyRsQualifiedNamedElement::from_psi_node(item.psi())?.qualified_name(db)
    }

    fn get_qualified_name_separator(&self) -> &'static str {
        "::"
    }
}

fn with_macros_scope(scope: &GlobalSearchScope) -> GlobalSearchScope {
    RsWithMacrosScope::new(scope.clone()).to_global_search_scope()
}
