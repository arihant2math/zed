//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve/indexes/RsMacroIndex.kt

use std::sync::Arc;

use rover_db::RoverDb;
use rover_db::cache::{CacheKey, CacheNs, Deps};
use rover_db::index::{GlobalSearchScope, SourceRootKind};
use rover_syntax::generated::nodes::RsMacro;
use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;

use crate::crate_::CrateExt;
use crate::psi::element::{AnyRsMod, PsiNode};
use crate::psi::ext::{CfgUtilsExt, PsiElementExt, RsElementExt, RsMacroExt, RsNamedElement};
use crate::psi::rs_file::RsFile;
use crate::resolve2::find_file_inclusion_points_for;
use crate::stubs::index::get_elements;
use crate::stubs::stub_indexing::RS_MACRO_INDEX;

const EXPORTED_KEY: CacheNs = CacheNs::new("RsMacroIndex.EXPORTED_KEY");

/// Exported `macro_rules!` macros, indexed by
/// [`RS_MACRO_INDEX`](crate::stubs::stub_indexing::RS_MACRO_INDEX).
pub struct RsMacroIndex;

impl RsMacroIndex {
    /// The exported macros of every crate root, without macros whose names are declared more than
    /// once (possible under `#[cfg]` attributes). Cached until the Rust structure changes.
    pub fn all_exported_macros(db: &RoverDb) -> Arc<FxHashMap<AnyRsMod, Vec<PsiNode<RsMacro>>>> {
        db.cached(
            CacheKey::project(EXPORTED_KEY),
            Deps::RUST_STRUCTURE,
            || Arc::new(collect_exported_macros(db)),
        )
    }
}

fn collect_exported_macros(db: &RoverDb) -> FxHashMap<AnyRsMod, Vec<PsiNode<RsMacro>>> {
    let mut result: FxHashMap<AnyRsMod, Vec<PsiNode<RsMacro>>> = FxHashMap::default();
    for key in db.stub_index_all_keys(&RS_MACRO_INDEX, &GlobalSearchScope::All) {
        for element in get_elements(db, &RS_MACRO_INDEX, &key, &GlobalSearchScope::All) {
            if is_valid_project_member(db, &element)
                && (element.has_macro_export(db) || element.is_rustc_doc_only_macro(db))
            {
                let Some(crate_root) = element.crate_root(db) else {
                    continue;
                };
                result.entry(crate_root).or_default().push(element);
            }
        }
    }

    // Remove macros with the same names (may exist under `#[cfg]` attrs).
    for macros in result.values_mut() {
        let mut names = FxHashSet::<SmolStr>::default();
        let mut duplicated_names = FxHashSet::<SmolStr>::default();
        for macro_ in macros.iter() {
            if let Some(name) = macro_.name(db)
                && !names.insert(name.clone())
            {
                duplicated_names.insert(name);
            }
        }
        macros.retain(|macro_| {
            macro_
                .name(db)
                .is_none_or(|name| !duplicated_names.contains(&name))
        });
    }
    result
}

/// `RsElement.isValidProjectMember` of an element of an indexed file: the file is enabled by
/// `cfg` in all its parent modules, belongs to a real crate and the element exists after
/// expansion.
fn is_valid_project_member(db: &RoverDb, element: &PsiNode<RsMacro>) -> bool {
    let Some(file) = element.containing_rs_file_skipping_code_fragments(db) else {
        return true;
    };
    if !is_file_deeply_enabled_by_cfg(db, &file) {
        return false;
    }
    let Some(crate_) = element.containing_crate(db).as_not_fake() else {
        return false;
    };
    element.exists_after_expansion_with_crate(db, Some(&crate_))
}

fn is_file_deeply_enabled_by_cfg(db: &RoverDb, file: &RsFile) -> bool {
    let Some(file_id) = file.file_id() else {
        return true;
    };
    if db.source_root(file_id) == SourceRootKind::MacroExpansion {
        // Macros are only expanded in cfg-enabled mods
        return true;
    }
    find_file_inclusion_points_for(db, file)
        .iter()
        .min_by_key(|point| point.mod_data.crate_)
        .is_none_or(|point| point.mod_data.is_deeply_enabled_by_cfg())
}
