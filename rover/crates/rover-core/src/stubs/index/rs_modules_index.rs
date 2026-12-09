//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/stubs/index/RsModulesIndex.kt

use rover_base::constants::MOD_RS_FILE;
use rover_base::stdext::CollectionsVecExt;
use rover_db::RoverDb;
use rover_db::index::GlobalSearchScope;
use rover_syntax::generated::nodes::RsModDeclItem;
use smol_str::SmolStr;

use crate::crate_::CrateExt;
use crate::psi::element::{AnyRsElement, PsiNode};
use crate::psi::ext::{CfgUtilsExt, PsiElementExt, RsElementExt, RsReferenceElement};
use crate::psi::rs_file::RsFile;
use crate::stubs::index::get_elements;
use crate::stubs::stub_indexing::RS_MODULES_INDEX;

/// `mod foo;` declarations by the lowercase name of the file they may refer to.
pub struct RsModulesIndex;

impl RsModulesIndex {
    /// The `mod` declarations that resolve to `mod_`. If several are found, those that are valid
    /// project members are preferred.
    pub fn get_declarations_for(db: &RoverDb, mod_: &RsFile) -> Vec<PsiNode<RsModDeclItem>> {
        let Some(key) = key(db, mod_) else {
            return Vec::new();
        };
        let target = AnyRsElement::from(mod_.clone());
        let process_elements = |key: &str| -> Vec<PsiNode<RsModDeclItem>> {
            get_elements(
                db,
                &RS_MODULES_INDEX,
                &SmolStr::new(key),
                &GlobalSearchScope::WithMacros,
            )
            .into_iter()
            .filter(|mod_decl| {
                mod_decl
                    .reference(db)
                    .and_then(|reference| reference.resolve(db))
                    .is_some_and(|resolved| resolved == target)
            })
            .collect()
        };

        let mut result = process_elements(&key);
        if mod_.is_mod_rs_file(db) && result.is_empty() {
            // Parent path will be empty for #[path = "mod.rs"]
            result = process_elements("");
        }

        let valid = result
            .clone()
            .single_or_filter(|mod_decl| is_valid_project_member(db, mod_decl));
        if valid.is_empty() { result } else { valid }
    }
}

/// We use case-insensitive name as a key, because certain file systems are case-insensitive. It
/// works correctly with case-sensitive file systems because of the resolve check in
/// [`RsModulesIndex::get_declarations_for`].
fn key(db: &RoverDb, mod_: &RsFile) -> Option<String> {
    let path = mod_.path(db)?;
    let name = if mod_.is_mod_rs_file(db) {
        path.parent()?.name().to_owned()
    } else {
        path.name_without_extension().to_owned()
    };
    Some(name.to_lowercase())
}

/// Whether the containing crate root is known for the element and the element is not excluded
/// from the project via `#[cfg]` on some level, `RsElement.isValidProjectMember`.
fn is_valid_project_member(db: &RoverDb, element: &PsiNode<RsModDeclItem>) -> bool {
    if element
        .containing_rs_file_skipping_code_fragments(db)
        .is_none()
    {
        return true;
    }
    let Some(crate_) = element.containing_crate(db).as_not_fake() else {
        return false;
    };
    element.exists_after_expansion_with_crate(db, Some(&crate_))
}
