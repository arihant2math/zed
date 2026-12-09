//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/MacroExpander.kt

use rover_db::RoverDb;

use crate::crate_::CrateRef;
use crate::macros::builtin::BuiltinMacroExpander;
use crate::macros::decl::DeclMacroExpander;
use crate::macros::errors::MacroExpansionError;
use crate::macros::proc::{ProcMacroExpander, ProcMacroExpansionError, RsProcMacroData};
use crate::macros::range_map::RangeMap;
use crate::macros::rs_macro_call_data::RsMacroCallData;
use crate::macros::rs_macro_data::RsMacroData;

/// Expands calls of macros defined by `T`, failing with `E`.
pub trait MacroExpander<T, E> {
    /// Expands `call` with the macro `def`, returning the expansion text and the mapping of its
    /// ranges to the call body.
    fn expand_macro_as_text_with_err(
        &self,
        db: &RoverDb,
        def: &T,
        call: &RsMacroCallData,
    ) -> Result<(String, RangeMap), E>;
}

/// Expands calls of macros of any kind by dispatching to the expander of the kind.
pub struct FunctionLikeMacroExpander {
    decl: DeclMacroExpander,
    proc: ProcMacroExpander,
    builtin: BuiltinMacroExpander,
}

impl FunctionLikeMacroExpander {
    pub fn new(
        decl: DeclMacroExpander,
        proc: ProcMacroExpander,
        builtin: BuiltinMacroExpander,
    ) -> FunctionLikeMacroExpander {
        FunctionLikeMacroExpander {
            decl,
            proc,
            builtin,
        }
    }

    /// The expander of macro calls in `crate_`: procedural macros are expanded with the
    /// toolchain of the Cargo project of the crate.
    pub fn for_crate(db: &RoverDb, crate_: &CrateRef) -> FunctionLikeMacroExpander {
        todo!()
    }
}

impl MacroExpander<RsMacroData, MacroExpansionError> for FunctionLikeMacroExpander {
    fn expand_macro_as_text_with_err(
        &self,
        db: &RoverDb,
        def: &RsMacroData,
        call: &RsMacroCallData,
    ) -> Result<(String, RangeMap), MacroExpansionError> {
        match def {
            RsMacroData::Decl(def) => self
                .decl
                .expand_macro_as_text_with_err(db, def, call)
                .map_err(MacroExpansionError::from),
            RsMacroData::Proc(def) => self
                .proc
                .expand_macro_as_text_with_err(db, def, call)
                .map_err(MacroExpansionError::from),
            RsMacroData::Builtin(def) => self
                .builtin
                .expand_macro_as_text_with_err(db, def, call)
                .map_err(MacroExpansionError::from),
        }
    }
}

/// Lowers doc comments of the call body to `#[doc]` attributes and expands the call with
/// [`ProcMacroExpander::expand_lowered_macro_as_text_with_err`]. Function-like calls fail with
/// [`ProcMacroExpansionError::ProcMacroExpansionIsDisabled`] unless function-like proc macro
/// expansion is enabled; attribute macro items are fixed up first if requested.
impl MacroExpander<RsProcMacroData, ProcMacroExpansionError> for ProcMacroExpander {
    fn expand_macro_as_text_with_err(
        &self,
        db: &RoverDb,
        def: &RsProcMacroData,
        call: &RsMacroCallData,
    ) -> Result<(String, RangeMap), ProcMacroExpansionError> {
        todo!()
    }
}
