//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve2/HangingModData.kt

use std::sync::Arc;

use rover_base::user_data::Key;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsModItem;
use smol_str::SmolStr;

use crate::psi::element::{AnyRsElement, AnyRsMod, PsiNode};
use crate::psi::ext::AnyRsItemsOwner;
use crate::resolve2::crate_def_map::{ModData, ModPath};
use crate::resolve2::facade_resolve::{DataPsiHelper, RsModInfo};
use crate::resolve2::util::DollarCrateHelper;

/// Consider code:
/// ```text
/// // mod scope
/// fn main() {  // local scope
///     use mod1::mod2;
///     if true {  // nested local scope
///         use mod2::func;
///         func();
///     }
/// }
/// ```
/// Here we have three scopes, the module scope and two local scopes. The module scope has a
/// usual [`ModData`] which is computed beforehand and stored in `DefMapService`. A local scope
/// has a hanging [`ModData`] which is computed on-demand. It lives in the "context" of the
/// containing mod [`ModData`]. New resolve in local scopes handles local imports and local
/// items, local bindings are handled using the old resolve.
///
/// `scope` is an `RsBlock` or an `RsCodeFragment`.
pub fn get_hanging_mod_info(db: &RoverDb, scope: &AnyRsItemsOwner) -> Option<RsModInfo> {
    todo!()
}

pub fn get_tmp_mod_info(db: &RoverDb, scope: &PsiNode<RsModItem>) -> Option<RsModInfo> {
    todo!()
}

pub fn get_hanging_mod_info_with_context_info(
    db: &RoverDb,
    scope: &AnyRsItemsOwner,
    context_info: &RsModInfo,
) -> RsModInfo {
    todo!()
}

pub fn get_local_mod_info(db: &RoverDb, scope: &AnyRsMod) -> Option<RsModInfo> {
    todo!()
}

pub fn get_nearest_ancestor_mod_info(db: &RoverDb, scope: &AnyRsItemsOwner) -> Option<RsModInfo> {
    todo!()
}

fn create_hanging_mod_data(
    db: &RoverDb,
    scope: &AnyRsItemsOwner,
    context_info: &RsModInfo,
) -> Arc<ModData> {
    todo!()
}

/// The hanging [`ModData`] of a scope, together with the stamps it was computed for.
static HANGING_MOD_DATA_KEY: Key<(Arc<ModData>, Vec<i64>)> = Key::new("HANGING_MOD_DATA_KEY");

fn get_context_mod_info(db: &RoverDb, element: &AnyRsElement) -> Option<RsModInfo> {
    todo!()
}

fn should_create_hanging_mod_info(db: &RoverDb, scope: &AnyRsItemsOwner) -> bool {
    todo!()
}

fn create_dollar_crate_helper(db: &RoverDb, scope: &AnyRsItemsOwner) -> Option<DollarCrateHelper> {
    todo!()
}

struct LocalScopeDataPsiHelper {
    scope: AnyRsItemsOwner,
    mod_data: Arc<ModData>,
    delegate: Option<Arc<dyn DataPsiHelper>>,
}

impl DataPsiHelper for LocalScopeDataPsiHelper {
    fn psi_to_data(&self, db: &RoverDb, scope: &AnyRsItemsOwner) -> Option<Arc<ModData>> {
        todo!()
    }

    fn data_to_psi(&self, db: &RoverDb, data: &ModData) -> Option<AnyRsItemsOwner> {
        todo!()
    }

    fn find_mod_data(&self, path: &ModPath) -> Option<Arc<ModData>> {
        find_hanging_mod_data(path, &self.mod_data)
            .or_else(|| self.delegate.as_ref()?.find_mod_data(path))
    }
}

pub fn find_hanging_mod_data(
    path: &ModPath,
    hanging_mod_data: &Arc<ModData>,
) -> Option<Arc<ModData>> {
    if *path == hanging_mod_data.path {
        return Some(hanging_mod_data.clone());
    }
    let relative_path = path.get_relative_path_to(&hanging_mod_data.path)?;
    hanging_mod_data.get_child_mod_data(&relative_path)
}

impl ModPath {
    /// `mod1::mod2::#block::local1::local2`.get_relative_path_to(`mod1::mod2::#block`) ==
    /// `local1::local2`
    fn get_relative_path_to(&self, parent: &ModPath) -> Option<Vec<SmolStr>> {
        parent
            .is_sub_path_of(self)
            .then(|| self.segments[parent.segments.len()..].to_vec())
    }
}
