//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/HardcodedProcMacroProperties.kt

use std::sync::LazyLock;

use rover_base::openapiext::utils::is_unit_test_mode;
use rustc_hash::FxHashMap;

/// Specifies predefined (hardcoded) behavior of some known procedural macros.
///
/// Maps `package name` to a mapping `macro name` => [`KnownProcMacroKind`].
static RS_HARDCODED_PROC_MACRO_ATTRIBUTES: LazyLock<
    FxHashMap<&'static str, FxHashMap<&'static str, KnownProcMacroKind>>,
> = LazyLock::new(|| {
    use KnownProcMacroKind::*;

    let table: &[(&str, &[(&str, KnownProcMacroKind)])] = &[
        (
            "tokio_macros",
            &[
                ("main", AsyncMain),
                ("main_rt", AsyncMain),
                ("test", AsyncTest),
                ("test_rt", AsyncTest),
            ],
        ),
        (
            "async_attributes",
            &[
                ("main", AsyncMain),
                ("test", AsyncTest),
                ("bench", AsyncBench),
            ],
        ),
        ("tracing_attributes", &[("instrument", Identity)]),
        ("proc_macro_error_attr", &[("proc_macro_error", Identity)]),
        ("actix_web_codegen", &[("main", AsyncMain)]),
        ("actix_derive", &[("main", AsyncMain), ("test", AsyncTest)]),
        ("serial_test_derive", &[("serial", TestWrapper)]),
        ("cortex_m_rt_macros", &[("entry", CustomMain)]),
        ("test_case", &[("test_case", CustomTest)]),
        ("ndk_macro", &[("main", CustomMain)]),
        ("quickcheck_macros", &[("quickcheck", CustomTest)]),
        ("async_recursion", &[("async_recursion", Identity)]),
        ("paw_attributes", &[("main", CustomMain)]),
        (
            "interpolate_name",
            &[("interpolate_test", CustomTestRename)],
        ),
        ("ntest_test_cases", &[("test_case", CustomTestRename)]),
        ("spandoc_attribute", &[("spandoc", Identity)]),
        (
            "log_derive",
            &[("logfn", Identity), ("logfn_inputs", Identity)],
        ),
        (
            "wasm_bindgen_test_macro",
            &[("wasm_bindgen_test", CustomTest)],
        ),
        ("test_env_log", &[("test", CustomTest)]),
        (
            "parameterized_macro",
            &[("parameterized", CustomTestRename)],
        ),
        (
            "alloc_counter_macro",
            &[("no_alloc", Identity), ("count_alloc", Identity)],
        ),
        ("uefi_macros", &[("entry", CustomMain)]),
        ("async_trait", &[("async_trait", AsyncTrait)]),
        ("sqlx_macros", &[("test", AsyncTest)]),
    ];
    table
        .iter()
        .map(|&(package, macros)| (package, macros.iter().copied().collect()))
        .collect()
});

pub fn get_hardcode_proc_macro_properties(
    package_name: &str,
    macro_name: &str,
) -> KnownProcMacroKind {
    if let Some(&kind) = RS_HARDCODED_PROC_MACRO_ATTRIBUTES
        .get(package_name)
        .and_then(|macros| macros.get(macro_name))
    {
        return kind;
    }

    if is_unit_test_mode()
        && package_name == "test_proc_macros"
        && matches!(
            macro_name,
            "attr_hardcoded_not_a_macro" | "attr_hardcoded_as_is"
        )
    {
        return KnownProcMacroKind::Identity;
    }

    KnownProcMacroKind::DefaultPure
}

/// Defines some kinds of already known (hardcoded) behavior of some procedural macros.
///
/// See `RS_HARDCODED_PROC_MACRO_ATTRIBUTES`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KnownProcMacroKind {
    /// No special behavior.
    DefaultPure,

    /// The expansion of a macro is the same as the input, i.e. the macro is a no-op.
    Identity,

    /// The macro defines an async `main` function. The signature of such function is
    /// similar to a usual `main` function except it requires `async` keyword.
    /// A code inside the function behaves like a usual code in an async context.
    AsyncMain,

    /// The macro defines an async test (`#[test]`) function. The signature of such
    /// function is similar to a usual test function except it requires `async` keyword.
    /// A code inside the function behaves like a usual code in an async context.
    AsyncTest,

    /// The macro defines an async benchmark (`#[bench]`) function. The signature of such
    /// function is similar to a usual bench function except it requires `async` keyword.
    /// A code inside the function behaves like a usual code in an async context.
    AsyncBench,

    /// Some additional attribute for test functions. Used in addition to `#[test]` attribute.
    TestWrapper,

    /// The macro defines an entry point (`main`) function with arbitrary name and signature.
    CustomMain,

    /// The macro defines a test function with arbitrary signature.
    CustomTest,

    /// The macro defines a test function with arbitrary signature and also renames that function.
    /// Also, the macro can produce multiple test functions.
    CustomTestRename,

    /// <https://crates.io/crates/async-trait>
    AsyncTrait,
}

impl KnownProcMacroKind {
    pub fn treat_as_builtin_attr(self) -> bool {
        self != KnownProcMacroKind::DefaultPure
    }
}
