//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/builtin/BuiltinMacroExpander.kt

use std::sync::Weak;

use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsFormatMacroArgument;

use crate::macros::errors::BuiltinMacroExpansionError;
use crate::macros::{
    MacroCallBody, MacroExpander, MappedText, RangeMap, RsBuiltinMacroData, RsMacroCallData,
};

const BUILTIN_FORMAT_MACROS: [&str; 2] = ["format_args", "format_args_nl"];

/// A macro expander for built-in macros like `concat!()` and `stringify!()`
#[derive(Debug, Clone)]
pub struct BuiltinMacroExpander {
    pub db: Weak<RoverDb>,
}

impl BuiltinMacroExpander {
    pub const EXPANDER_VERSION: u32 = 3;

    pub fn new(db: Weak<RoverDb>) -> BuiltinMacroExpander {
        BuiltinMacroExpander { db }
    }
}

impl MacroExpander<RsBuiltinMacroData, BuiltinMacroExpansionError> for BuiltinMacroExpander {
    fn expand_macro_as_text_with_err(
        &self,
        def: &RsBuiltinMacroData,
        call: &RsMacroCallData,
    ) -> Result<(String, RangeMap), BuiltinMacroExpansionError> {
        let MacroCallBody::FunctionLike { text } = &call.macro_body else {
            return Err(BuiltinMacroExpansionError);
        };
        if !BUILTIN_FORMAT_MACROS.contains(&def.name.as_str()) {
            return Err(BuiltinMacroExpansionError);
        }
        let db = self.db.upgrade().ok_or(BuiltinMacroExpansionError)?;
        let format_macro =
            parse_macro_body_as_format(&db, text).ok_or(BuiltinMacroExpansionError)?;
        let result = handle_format_macro(def.name.as_str(), text, &format_macro)
            .ok_or(BuiltinMacroExpansionError)?;
        Ok((result.text, result.ranges))
    }
}

fn parse_macro_body_as_format(
    db: &RoverDb,
    macro_body_text: &str,
) -> Option<RsFormatMacroArgument> {
    todo!()
}

fn handle_format_macro(
    macro_name: &str,
    macro_text: &str,
    format: &RsFormatMacroArgument,
) -> Option<MappedText> {
    todo!()
}
