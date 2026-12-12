//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve2/HangingModData.kt

use std::sync::Arc;

use rover_base::openapiext::get_cached_or_compute;
use rover_base::user_data::{Key, UserDataMap};
use rover_db::{CacheKey, CacheNs, Deps, RoverDb};
use rover_syntax::generated::nodes::{RsFunction, RsModItem};
use smol_str::SmolStr;

use crate::macros::decl::{MACRO_DOLLAR_CRATE_IDENTIFIER, MACRO_DOLLAR_CRATE_IDENTIFIER_REGEX};
use crate::macros::rs_expanded_element::RsExpandedElementPsiElementExt;
use crate::psi::element::{AnyRsElement, AnyRsMod, FromPsiNode, PsiElement, PsiNode};
use crate::psi::ext::{
    AnyRsItemElement, AnyRsItemsOwner, CfgUtilsExt, PsiElementExt, RsItemsOwnerExt,
    RsModRsItemsOwnerExt, RsModificationTrackerOwner, RsNamedElement,
};
use crate::psi::ext::{AnyRsPossibleMacroCall, RsPossibleMacroCallExt};
use crate::resolve2::crate_def_map::{ModData, ModPath};
use crate::resolve2::def_collector::DefCollector;
use crate::resolve2::facade_build_def_map::CollectorContext;
use crate::resolve2::facade_resolve::{
    DataPsiHelper, FacadeResolveRsMacroCallExt, RsModInfo, get_mod_info,
};
use crate::resolve2::mod_collector::{ModCollectorContext, collect_scope};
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
    debug_assert!(
        matches!(scope, AnyRsItemsOwner::Block(_))
            || scope
                .containing_file(db)
                .is_some_and(|file| file.as_code_fragment().is_some()),
        "a hanging scope is a block or a code fragment"
    );
    db.cached(
        CacheKey::new(HANGING_MOD_INFO, scope.node_key()),
        HANGING_MOD_INFO_DEPS,
        || {
            if !should_create_hanging_mod_info(db, scope) {
                return None;
            }
            let context_info = get_context_mod_info(db, &scope_to_element(scope)?)?;
            Some(get_hanging_mod_info_with_context_info(
                db,
                scope,
                &context_info,
            ))
        },
    )
}

const HANGING_MOD_INFO: CacheNs = CacheNs::new("HANGING_MOD_INFO");

/// The dependencies of the cached infos of local scopes. Name resolution asks for the info of
/// every enclosing scope of every path, while the info only changes with the PSI and the def
/// maps.
pub(crate) const HANGING_MOD_INFO_DEPS: Deps =
    Deps::RUST_STRUCTURE.union(Deps::CARGO).union(Deps::PSI_ANY);

pub fn get_tmp_mod_info(db: &RoverDb, scope: &PsiNode<RsModItem>) -> Option<RsModInfo> {
    let context = AnyRsMod::from_psi_node(scope.context(db)?)?;
    let context_info = get_mod_info(db, &context.into())?;
    Some(get_hanging_mod_info_with_context_info(
        db,
        &AnyRsItemsOwner::ModItem(scope.clone()),
        &context_info,
    ))
}

pub fn get_hanging_mod_info_with_context_info(
    db: &RoverDb,
    scope: &AnyRsItemsOwner,
    context_info: &RsModInfo,
) -> RsModInfo {
    let def_map = &context_info.def_map;
    let context_data = &context_info.mod_data;
    let modification_stamp = match scope.stub_ancestor_strict::<PsiNode<RsFunction>>(db) {
        Some(function) => function.modification_tracker(db).get() as i64,
        None => file_modification_stamp(db, scope),
    };
    let dependencies = vec![
        def_map.timestamp,
        context_data.timestamp,
        modification_stamp,
    ];

    let hanging_mod_data = get_cached_hanging_mod_data(db, scope, dependencies, || {
        create_hanging_mod_data(db, scope, context_info)
    });
    let data_psi_helper = Arc::new(LocalScopeDataPsiHelper {
        scope: scope.clone(),
        mod_data: hanging_mod_data.clone(),
        delegate: context_info.data_psi_helper.clone(),
    });
    RsModInfo::new(
        def_map.clone(),
        hanging_mod_data,
        context_info.crate_.clone(),
        Some(data_psi_helper),
    )
}

pub fn get_local_mod_info(db: &RoverDb, scope: &AnyRsMod) -> Option<RsModInfo> {
    let context = scope.context(db)?;
    let context_info = match AnyRsItemsOwner::from_psi_node(context)? {
        block @ AnyRsItemsOwner::Block(_) => get_hanging_mod_info(db, &block)?,
        // `fn f() { mod outer { mod inner {} } }`
        AnyRsItemsOwner::ModItem(parent) => get_local_mod_info(db, &AnyRsMod::ModItem(parent))?,
        _ => return None,
    };

    let name = scope.name(db)?;
    let mod_data = context_info
        .mod_data
        .child_modules
        .read()
        .get(&name)?
        .clone();
    let data_psi_helper = Arc::new(LocalScopeDataPsiHelper {
        scope: scope.clone().into(),
        mod_data: mod_data.clone(),
        delegate: context_info.data_psi_helper.clone(),
    });
    Some(RsModInfo::new(
        context_info.def_map.clone(),
        mod_data,
        context_info.crate_.clone(),
        Some(data_psi_helper),
    ))
}

pub fn get_nearest_ancestor_mod_info(db: &RoverDb, scope: &AnyRsItemsOwner) -> Option<RsModInfo> {
    if !matches!(scope, AnyRsItemsOwner::Block(_)) {
        return get_mod_info(db, scope);
    }

    get_hanging_mod_info(db, scope).or_else(|| get_context_mod_info(db, &scope_to_element(scope)?))
}

fn create_hanging_mod_data(
    db: &RoverDb,
    scope: &AnyRsItemsOwner,
    context_info: &RsModInfo,
) -> Arc<ModData> {
    let def_map = &context_info.def_map;
    let context_data = &context_info.mod_data;
    let crate_ = &context_info.crate_;

    let path_segment = match scope {
        AnyRsItemsOwner::ModItem(mod_item) => {
            let name = mod_item.name(db);
            format!("local#{}", name.as_deref().unwrap_or("null"))
        }
        _ => "#block".to_owned(),
    };
    let hanging_mod_data = ModData::new(
        context_data.parent().as_ref(),
        context_data.crate_,
        context_data.path.append(path_segment.as_str().into()),
        // Affects `resolve_macro_call_to_legacy_macro_def_info`
        context_data.macro_index.append(i32::MAX),
        context_data.is_deeply_enabled_by_cfg_outer,
        scope.is_enabled_by_cfg_with_crate(db, crate_),
        context_data.is_cfg_test_only,
        None,
        String::new(),
        None,
        false,
        false,
        false,
        false,
        Some(context_data.clone()),
        matches!(scope, AnyRsItemsOwner::Block(_)),
        format!("{path_segment} in {}", context_data.crate_description),
    );

    let mut collector_context =
        CollectorContext::new(crate_.clone(), Some(hanging_mod_data.clone()));
    {
        let mut mod_collector_context = ModCollectorContext::new(def_map, &mut collector_context);
        let dollar_crate_helper = create_dollar_crate_helper(db, scope);
        collect_scope(
            db,
            scope,
            &hanging_mod_data,
            &mut mod_collector_context,
            hanging_mod_data.macro_index.clone(),
            dollar_crate_helper.as_ref(),
            None,
            false,
        );
    }

    DefCollector::new(db, def_map, collector_context, None).collect();
    hanging_mod_data
}

/// The hanging [`ModData`] of a scope, together with the stamps it was computed for.
static HANGING_MOD_DATA_KEY: Key<(Arc<ModData>, Vec<i64>)> = Key::new("HANGING_MOD_DATA_KEY");

const HANGING_MOD_DATA_HOLDER: CacheNs = CacheNs::new("HANGING_MOD_DATA_HOLDER");

/// Kept apart from the syntax tree, like the user data of a PSI element, so that a stubbed
/// scope does not load the tree of its file.
fn get_cached_hanging_mod_data(
    db: &RoverDb,
    scope: &AnyRsItemsOwner,
    dependencies: Vec<i64>,
    compute: impl FnOnce() -> Arc<ModData>,
) -> Arc<ModData> {
    let holder = db.cached(
        CacheKey::new(HANGING_MOD_DATA_HOLDER, scope.node_key()),
        Deps::NONE,
        || Arc::new(UserDataMap::new()),
    );
    get_cached_or_compute(&holder, &HANGING_MOD_DATA_KEY, dependencies, compute)
}

fn file_modification_stamp(db: &RoverDb, scope: &AnyRsItemsOwner) -> i64 {
    scope
        .containing_file(db)
        .and_then(|file| file.as_file()?.file_id())
        .map_or(0, |file_id| {
            db.revisions().file_content_rev(file_id).0 as i64
        })
}

fn scope_to_element(scope: &AnyRsItemsOwner) -> Option<AnyRsElement> {
    AnyRsElement::from_psi_node(scope.psi())
}

fn get_context_mod_info(db: &RoverDb, element: &AnyRsElement) -> Option<RsModInfo> {
    let context = element.context_strict::<AnyRsItemsOwner>(db)?;
    match &context {
        AnyRsItemsOwner::File(_) | AnyRsItemsOwner::ModItem(_) => get_mod_info(db, &context),
        AnyRsItemsOwner::Block(_) if should_create_hanging_mod_info(db, &context) => {
            get_hanging_mod_info(db, &context)
        }
        AnyRsItemsOwner::Block(_) | AnyRsItemsOwner::ReplCodeFragment(_) => {
            get_context_mod_info(db, &scope_to_element(&context)?)
        }
    }
}

fn should_create_hanging_mod_info(db: &RoverDb, scope: &AnyRsItemsOwner) -> bool {
    scope.items_and_macros(db).iter().any(|element| {
        matches!(element, AnyRsElement::Macro(_) | AnyRsElement::MacroCall(_))
            || AnyRsItemElement::can_cast(element.raw_kind())
    })
}

fn create_dollar_crate_helper(db: &RoverDb, scope: &AnyRsItemsOwner) -> Option<DollarCrateHelper> {
    let AnyRsPossibleMacroCall::MacroCall(call) =
        scope.find_macro_call_expanded_from_non_recursive(db)?
    else {
        return None;
    };
    let expansion = call.expansion(db)?;
    let expansion_text = expansion.file.text(db);
    if !expansion_text.contains(MACRO_DOLLAR_CRATE_IDENTIFIER) {
        return None;
    }

    let def_crate = call.resolve_to_macro_and_get_containing_crate(db)?.id()?;
    let ranges_in_expansion = MACRO_DOLLAR_CRATE_IDENTIFIER_REGEX
        .find_iter(&expansion_text)
        .map(|it| (it.start() as i32, def_crate))
        .collect();
    // TODO: Proper implementation with support of `def_has_local_inner_macros`, macro expanded
    // to macro, etc
    Some(DollarCrateHelper::new(
        expansion.ranges(db).as_ref().clone(),
        ranges_in_expansion,
        false,
        def_crate,
    ))
}

struct LocalScopeDataPsiHelper {
    scope: AnyRsItemsOwner,
    mod_data: Arc<ModData>,
    delegate: Option<Arc<dyn DataPsiHelper>>,
}

impl DataPsiHelper for LocalScopeDataPsiHelper {
    fn psi_to_data(&self, db: &RoverDb, scope: &AnyRsItemsOwner) -> Option<Arc<ModData>> {
        if scope.node_key() == self.scope.node_key() {
            return Some(self.mod_data.clone());
        }
        self.delegate.as_ref()?.psi_to_data(db, scope)
    }

    fn data_to_psi(&self, db: &RoverDb, data: &ModData) -> Option<AnyRsItemsOwner> {
        if std::ptr::eq(data, Arc::as_ptr(&self.mod_data)) {
            return Some(self.scope.clone());
        }
        if let Some(relative_path) = data.path.get_relative_path_to(&self.mod_data.path) {
            return relative_path
                .iter()
                .try_fold(self.scope.clone(), |scope, segment| {
                    scope.get_child_module(db, segment).map(Into::into)
                });
        }
        self.delegate.as_ref()?.data_to_psi(db, data)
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
