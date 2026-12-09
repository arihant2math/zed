//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/navigation/goto/RsNavigationContributorBase.kt

use rover_core::psi::element::{AnyRsNamedElement, RsNode};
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

    fn process_names(
        &self,
        db: &RoverDb,
        scope: &GlobalSearchScope,
        processor: &mut dyn FnMut(&str) -> bool,
    ) {
        todo!()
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
        todo!()
    }

    fn get_qualified_name(&self, db: &RoverDb, item: &AnyRsNamedElement) -> Option<String> {
        todo!()
    }

    fn get_qualified_name_separator(&self) -> &'static str {
        "::"
    }
}

fn with_macros_scope(scope: &GlobalSearchScope) -> GlobalSearchScope {
    RsWithMacrosScope::new(scope.clone()).to_global_search_scope()
}
