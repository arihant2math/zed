//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve2/util/DollarCrateUtil.kt

use rustc_hash::FxHashMap;
use smol_str::SmolStr;

use crate::crate_::CratePersistentId;
use crate::macros::range_map::RangeMap;
use crate::macros::shared_cache::ExpansionResultOk;
use crate::resolve2::{MacroCallInfo, MacroDefInfo};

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
    todo!()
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
        todo!()
    }

    /// The map of the `MACRO_DOLLAR_CRATE_IDENTIFIER` occurrences in the body of a macro call of
    /// the expansion, e.g. `foo! { ... $crate ... }`.
    pub fn get_dollar_crate_map(
        &self,
        start_offset_in_expansion: i32,
        end_offset_in_expansion: i32,
    ) -> DollarCrateMap {
        todo!()
    }

    fn filter_ranges_inside(
        &self,
        macro_start: i32,
        macro_end: i32,
    ) -> FxHashMap<i32, CratePersistentId> {
        todo!()
    }
}

/// An entry `(index, crate_id)` of the returned map means that `expansion.text` contains
/// `MACRO_DOLLAR_CRATE_IDENTIFIER` corresponding to `crate_id` at `index`.
fn find_crate_id_for_each_dollar_crate(
    expansion: &ExpansionResultOk,
    call: &MacroCallInfo,
    def_crate: CratePersistentId,
) -> FxHashMap<i32, CratePersistentId> {
    todo!()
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
