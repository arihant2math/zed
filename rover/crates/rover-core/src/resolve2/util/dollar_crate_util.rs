//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve2/util/DollarCrateUtil.kt

use rover_base::openapiext::test_assert;
use rustc_hash::FxHashMap;
use smol_str::SmolStr;

use crate::crate_::CratePersistentId;
use crate::macros::decl::MACRO_DOLLAR_CRATE_IDENTIFIER;
use crate::macros::macro_call_body::MacroCallBody;
use crate::macros::range_map::RangeMap;
use crate::macros::shared_cache::ExpansionResultOk;
use crate::resolve2::crate_def_map::RESOLVE_LOG;
use crate::resolve2::{MacroCallInfo, MacroDefInfo};

const DOLLAR_CRATE_LEN: i32 = MACRO_DOLLAR_CRATE_IDENTIFIER.len() as i32;

/// Creates the helper resolving the `MACRO_DOLLAR_CRATE_IDENTIFIER` occurrences of the expansion
/// of `call`, or `None` if there is nothing to resolve.
///
/// For each `DeclMacroDefInfo` and [`MacroCallInfo`] we maintain a map from the offsets of the
/// `MACRO_DOLLAR_CRATE_IDENTIFIER` occurrences in their text to the corresponding
/// [`CratePersistentId`]. When a macro call is expanded, every occurrence of
/// `MACRO_DOLLAR_CRATE_IDENTIFIER` in `expansion.text` comes from:
/// - `$crate` of the macro itself (`macro_rules`): the crate of the definition is used,
/// - `MACRO_DOLLAR_CRATE_IDENTIFIER` of the macro itself (`macro_rules`): the map of the
///   `DeclMacroDefInfo` is used,
/// - `MACRO_DOLLAR_CRATE_IDENTIFIER` of the macro call: the map of the [`MacroCallInfo`] is used.
pub fn create_dollar_crate_helper(
    call: &MacroCallInfo,
    def: &MacroDefInfo,
    expansion: &ExpansionResultOk,
) -> Option<DollarCrateHelper> {
    let ranges_in_file = find_crate_id_for_each_dollar_crate(expansion, call, def.crate_());
    let has_local_inner_macros =
        matches!(def, MacroDefInfo::Decl(def) if def.has_local_inner_macros);
    if ranges_in_file.is_empty() && !has_local_inner_macros {
        return None;
    }
    Some(DollarCrateHelper::new(
        expansion.ranges.clone(),
        ranges_in_file,
        has_local_inner_macros,
        def.crate_(),
    ))
}

/// Resolves `MACRO_DOLLAR_CRATE_IDENTIFIER` in the paths of a macro expansion. The interesting
/// elements are:
/// - `RsUseItem`, if its path starts with `MACRO_DOLLAR_CRATE_IDENTIFIER`,
/// - `RsMacroCall`, if its path starts with `MACRO_DOLLAR_CRATE_IDENTIFIER` or its body contains
///   `MACRO_DOLLAR_CRATE_IDENTIFIER`,
/// - `RsMacro`, if its body contains `MACRO_DOLLAR_CRATE_IDENTIFIER`.
#[derive(Debug, Clone)]
pub struct DollarCrateHelper {
    /// Between `call.body` and the expanded text.
    ranges: RangeMap,
    /// Between the expanded text and crate ids.
    ranges_in_expansion: FxHashMap<i32, CratePersistentId>,
    def_has_local_inner_macros: bool,
    def_crate: CratePersistentId,
}

impl DollarCrateHelper {
    pub fn new(
        ranges: RangeMap,
        ranges_in_expansion: FxHashMap<i32, CratePersistentId>,
        def_has_local_inner_macros: bool,
        def_crate: CratePersistentId,
    ) -> Self {
        DollarCrateHelper {
            ranges,
            ranges_in_expansion,
            def_has_local_inner_macros,
            def_crate,
        }
    }

    /// Adds the crate id to a path of the expansion:
    /// - `use $crate::foo;` and `$crate::foo! { ... }` get the crate of their `$crate`,
    /// - `foo!()` expanded from a `#[macro_export(local_inner_macros)]` definition gets the crate
    ///   of the definition.
    pub fn convert_path(&self, path: &[SmolStr], offset_in_expansion: i32) -> Vec<SmolStr> {
        let with_crate_id = |crate_id: CratePersistentId, path: &[SmolStr]| {
            [
                SmolStr::new(MACRO_DOLLAR_CRATE_IDENTIFIER),
                SmolStr::new(crate_id.raw().to_string()),
            ]
            .into_iter()
            .chain(path.iter().cloned())
            .collect()
        };
        if path
            .first()
            .is_some_and(|it| it == MACRO_DOLLAR_CRATE_IDENTIFIER)
        {
            match self.ranges_in_expansion.get(&offset_in_expansion) {
                Some(&crate_id) => with_crate_id(crate_id, &path[1..]),
                None => {
                    tracing::error!(
                        target: RESOLVE_LOG,
                        "Can't find crate for path starting with $crate"
                    );
                    path.to_vec()
                }
            }
        } else if self.def_has_local_inner_macros {
            let path_offset_in_call = self
                .ranges
                .map_offset_from_expansion_to_call_body_bool(offset_in_expansion as u32, false);
            let is_expanded_from_def = path_offset_in_call.is_none();
            if !is_expanded_from_def {
                return path.to_vec();
            }
            with_crate_id(self.def_crate, path)
        } else {
            path.to_vec()
        }
    }

    /// The map of the `MACRO_DOLLAR_CRATE_IDENTIFIER` occurrences in the body of a macro call of
    /// the expansion, e.g. `foo! { ... $crate ... }`.
    pub fn get_dollar_crate_map(
        &self,
        start_offset_in_expansion: i32,
        end_offset_in_expansion: i32,
    ) -> DollarCrateMap {
        let ranges_in_macro = self
            .filter_ranges_inside(start_offset_in_expansion, end_offset_in_expansion)
            .into_iter()
            .map(|(offset_in_expansion, crate_id)| {
                let offset_in_macro = offset_in_expansion - start_offset_in_expansion;
                (offset_in_macro, crate_id)
            })
            .collect();
        DollarCrateMap::new(ranges_in_macro)
    }

    fn filter_ranges_inside(
        &self,
        macro_start: i32,
        macro_end: i32,
    ) -> FxHashMap<i32, CratePersistentId> {
        self.ranges_in_expansion
            .iter()
            .filter(|&(&range_start, _)| {
                let range_end = range_start + DOLLAR_CRATE_LEN;
                macro_start <= range_start && range_end <= macro_end
            })
            .map(|(&range_start, &crate_id)| (range_start, crate_id))
            .collect()
    }
}

/// An entry `(index, crate_id)` of the returned map means that `expansion.text` contains
/// `MACRO_DOLLAR_CRATE_IDENTIFIER` corresponding to `crate_id` at `index`.
fn find_crate_id_for_each_dollar_crate(
    expansion: &ExpansionResultOk,
    call: &MacroCallInfo,
    def_crate: CratePersistentId,
) -> FxHashMap<i32, CratePersistentId> {
    let ranges = &expansion.ranges;
    expansion
        .dollar_crate_occurrences
        .iter()
        .filter_map(|&index_in_expanded_text| {
            let index_in_call_body =
                ranges.map_offset_from_expansion_to_call_body_bool(index_in_expanded_text, false);
            let crate_id = match index_in_call_body {
                Some(index_in_call_body) => {
                    if let MacroCallBody::FunctionLike { text } = &call.body {
                        test_assert(|| {
                            let start = index_in_call_body as usize;
                            text.get(start..start + MACRO_DOLLAR_CRATE_IDENTIFIER.len())
                                == Some(MACRO_DOLLAR_CRATE_IDENTIFIER)
                        });
                    }
                    let crate_id = call
                        .dollar_crate_map
                        .map_offset_from_expansion_to_call_body(index_in_call_body as i32);
                    match crate_id {
                        Some(crate_id) => crate_id,
                        None => {
                            tracing::error!(
                                target: RESOLVE_LOG,
                                "Unexpected macro expansion. Macro call: '{call}', expansion: '{}'",
                                expansion.text
                            );
                            return None;
                        }
                    }
                }
                // There can be `MACRO_DOLLAR_CRATE_IDENTIFIER` in the macro body (and not only
                // `$crate`), which a `RangeMap` between `expansion.text` and the body would find.
                None => def_crate,
            };
            Some((index_in_expanded_text as i32, crate_id))
        })
        .collect()
}

/// The crates of the `$crate` occurrences in the body of a macro call, keyed by their offsets
/// in the body: for `foo! { ... $crate ... }` the offset of `$crate` from the start of
/// `{ ... }`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DollarCrateMap {
    ranges: FxHashMap<i32, CratePersistentId>,
}

impl DollarCrateMap {
    pub fn new(ranges: FxHashMap<i32, CratePersistentId>) -> Self {
        DollarCrateMap { ranges }
    }

    pub fn empty() -> Self {
        Self::default()
    }

    pub fn map_offset_from_expansion_to_call_body(&self, offset: i32) -> Option<CratePersistentId> {
        self.ranges.get(&offset).copied()
    }
}
