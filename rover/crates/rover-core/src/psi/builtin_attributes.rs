//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/BuiltinAttributes.kt

use std::sync::LazyLock;

use rover_base::bundle::BUILTIN_ATTRIBUTES_JSON;
use rustc_hash::FxHashMap;
use serde::Deserialize;
use smol_str::SmolStr;

/// Bump each time `RS_BUILTIN_ATTRIBUTES` content is modified (that is, `builtin-attributes.json`
/// content is modified).
pub const RS_BUILTIN_ATTRIBUTES_VERSION: i32 = 3;

pub static RS_BUILTIN_ATTRIBUTES: LazyLock<FxHashMap<SmolStr, AttributeInfo>> =
    LazyLock::new(load_attributes);

/// The tools whose attributes (`#[rustfmt::skip]`, `#[diagnostic::on_unimplemented]`, ...) are
/// known to the compiler without `#![register_tool]`, the predefined tools of `registered_tools`
/// in `compiler/rustc_resolve/src/macros.rs`.
pub const RS_BUILTIN_TOOL_ATTRIBUTES: &[&str] =
    &["rustfmt", "clippy", "diagnostic", "miri", "rust_analyzer"];

/// The built-in attribute macros that the standard preludes re-export. Like any item of the std
/// prelude they are reachable by path (`#[::core::prelude::v1::derive(..)]`) and are shadowed by
/// attribute macros of the same name from the `macro_use` prelude.
pub const RS_PRELUDE_BUILTIN_ATTRIBUTE_MACROS: &[&str] = &[
    "derive",
    "derive_const",
    "test",
    "bench",
    "test_case",
    "global_allocator",
    "alloc_error_handler",
    "cfg_accessible",
];

/// The built-in attribute macro that the path `segments` refers to if it is a path through a
/// standard prelude, like `core::prelude::v1::derive` or `::std::prelude::rust_2021::test`.
pub fn prelude_builtin_attribute_macro<S: AsRef<str>>(segments: &[S]) -> Option<&'static str> {
    let [krate, prelude, module, name] = segments else {
        return None;
    };
    let is_prelude_module = matches!(
        module.as_ref(),
        "v1" | "rust_2015" | "rust_2018" | "rust_2021" | "rust_2024"
    );
    if !matches!(krate.as_ref(), "core" | "std")
        || prelude.as_ref() != "prelude"
        || !is_prelude_module
    {
        return None;
    }
    RS_PRELUDE_BUILTIN_ATTRIBUTE_MACROS
        .iter()
        .copied()
        .find(|builtin| *builtin == name.as_ref())
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AttributeInfo {
    BuiltinAttributeInfo(BuiltinAttributeInfo),
    BuiltinProcMacroInfo,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Deserialize)]
pub struct BuiltinAttributeInfo {
    pub name: String,
    #[serde(rename = "type")]
    pub type_: AttributeType,
    pub template: AttributeTemplate,
    pub duplicates: AttributeDuplicates,
    pub gated: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
pub enum AttributeType {
    Normal,
    CrateLevel,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Deserialize)]
pub struct AttributeTemplate {
    pub word: bool,
    pub list: Option<String>,
    #[serde(rename = "nameValueStr")]
    pub name_value_str: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
pub enum AttributeDuplicates {
    DuplicatesOk,
    WarnFollowing,
    WarnFollowingWordOnly,
    ErrorFollowing,
    ErrorPreceding,
    FutureWarnFollowing,
    FutureWarnPreceding,
}

fn load_attributes() -> FxHashMap<SmolStr, AttributeInfo> {
    let attribute_list: Vec<BuiltinAttributeInfo> =
        match serde_json::from_str(BUILTIN_ATTRIBUTES_JSON) {
            Ok(list) => list,
            Err(error) => {
                tracing::error!("Can't parse `compiler-info/builtin-attributes.json`: {error}");
                Vec::new()
            }
        };

    let mut attributes: FxHashMap<SmolStr, AttributeInfo> = attribute_list
        .into_iter()
        .map(|info| {
            (
                SmolStr::new(&info.name),
                AttributeInfo::BuiltinAttributeInfo(info),
            )
        })
        .collect();

    // Internal stdlib proc macros, and proc macros from stdlib defined like
    // `pub macro test($item:item) {}`.
    // Don't forget to bump `RS_BUILTIN_ATTRIBUTES_VERSION` each time this list is modified!
    for name in [
        "simd_test",
        "assert_instr",
        "derive",
        "derive_const",
        "test",
        "bench",
        "test_case",
        "global_allocator",
        "alloc_error_handler",
        "cfg_accessible",
    ] {
        attributes.insert(
            SmolStr::new_static(name),
            AttributeInfo::BuiltinProcMacroInfo,
        );
    }

    attributes
}
