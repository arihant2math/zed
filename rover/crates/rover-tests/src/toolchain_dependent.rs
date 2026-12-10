//! Tests whose expectations come from the standard library or the tools of the Rust releases
//! intellij-rust was tested with. Upstream would have marked them with `@MaxRustcVersion` once
//! the toolchain moved on; they are skipped when the toolchain of the machine is newer.

use rover_test_harness::json_runner::CorpusRunner;

/// `(class, method, first Rust release with the change, what changed)`.
const TESTS: &[(&str, &str, &str, &str)] = &[
    (
        "RsMacroGraphWalkerTest",
        "test thread_local 1",
        "1.92",
        "`thread_local!` to match `$($tt:tt)+` only",
    ),
    (
        "RsMacroGraphWalkerTest",
        "test thread_local 2",
        "1.92",
        "`thread_local!` to match `$($tt:tt)+` only",
    ),
    (
        "RsMacroExpansionTest",
        "test standard 'vec!'",
        "1.86",
        "`vec!` to expand without `#[rustc_box]`",
    ),
    (
        "AutoImportFixStdTest",
        "test import item from proc_macro",
        "1.95",
        "`proc_macro::bridge::server` to have no `TokenStream` trait",
    ),
    (
        "CargoWithToolchainCommandCompletionProviderTest",
        "test target triple completion includes popular targets",
        "1.84",
        "the targets of rustc to have no `wasm32-wasi`",
    ),
    (
        "RsExternalLinterPassTest",
        "test don't add reference to index for compiler errors not from index",
        "1.91",
        "the notes of lints to name their lint group",
    ),
    (
        "RsExternalLinterPassTest",
        "test handle hyperlinks in errors 2",
        "1.72",
        "Clippy to also report `unwrap()` on `Some` values (`unnecessary_literal_unwrap`)",
    ),
    (
        "ApplySuggestionFixTest",
        "test multi-fix suggestion",
        "1.89",
        "Clippy to report `unnecessary_wraps` on the signature of the function, not on its body",
    ),
];

pub fn register(runner: &mut CorpusRunner) {
    for &(class, method, since, change) in TESTS {
        runner.register_toolchain_dependent(class, method, since, change);
    }
}
