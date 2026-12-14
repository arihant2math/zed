//! The intellij-rust test suite run against the Rover engine: [`engine::RoverEngine`]
//! implements the harness hooks with the real engine, and the five test binaries run the
//! extracted test corpus partitioned by area, together with the hand-ported tests.

#[cfg(test)]
mod async_closure_tests;
#[cfg(test)]
mod async_fn_in_trait_tests;
#[cfg(test)]
mod builtin_macro_tests;
#[cfg(test)]
mod call_hierarchy_tests;
mod cargo;
#[cfg(test)]
mod cargo_manifest_tests;
#[cfg(test)]
mod compiler_features_tests;
#[cfg(test)]
mod completion_inference_reuse_tests;
mod core;
#[cfg(test)]
mod crate_def_map_impls_tests;
#[cfg(test)]
mod default_completion_tests;
#[cfg(test)]
mod dependency_test_macros_tests;
#[cfg(test)]
mod diagnostic_attribute_tests;
#[cfg(test)]
mod edition_2024_tests;
pub mod engine;
#[cfg(test)]
mod false_positive_regression_tests;
#[cfg(test)]
mod find_usages_scope_tests;
#[cfg(test)]
mod format_macro_tests;
#[cfg(test)]
mod hang_regression_tests;
mod ide;
#[cfg(test)]
mod inline_const_tests;
#[cfg(test)]
mod let_chains_tests;
#[cfg(test)]
mod lint_expect_tests;
#[cfg(test)]
mod macro_metavar_expr_tests;
#[cfg(test)]
mod macro_resolution_bugs_tests;
#[cfg(test)]
mod mir_borrowck_tests;
#[cfg(test)]
mod optimize_imports_tests;
mod performance_tests;
#[cfg(test)]
mod persistent_caches_tests;
#[cfg(test)]
mod precise_capturing_tests;
#[cfg(test)]
mod proc_macro_tests;
mod psi_util;
#[cfg(test)]
mod q4_assoc_bound_tests;
#[cfg(test)]
mod q4_builtin_attribute_tests;
#[cfg(test)]
mod q4_doctest_tests;
#[cfg(test)]
mod q4_empty_match_tests;
#[cfg(test)]
mod q4_method_probe_tests;
#[cfg(test)]
mod q4_parser_tests;
#[cfg(test)]
mod q4_stale_psi_tests;
#[cfg(test)]
mod q4_trait_selection_tests;
#[cfg(test)]
mod qa_q3_regression_tests;
#[cfg(test)]
mod raw_borrow_and_const_tests;
mod runconfig;
#[cfg(test)]
mod runnables_tests;
#[cfg(test)]
mod rustfmt_tests;
mod slow_tests;
mod toml;
mod toolchain_dependent;
#[cfg(test)]
mod trait_upcasting_tests;
#[cfg(test)]
mod u3_attr_edit_latency_tests;
#[cfg(test)]
mod u3_cfg_params_args_tests;
#[cfg(test)]
mod u3_dyn_static_impl_tests;
#[cfg(test)]
mod u3_metadata_failure_tests;
#[cfg(test)]
mod u3_nostd_test_cfg_tests;
#[cfg(test)]
mod u3_pat_field_attr_tests;
#[cfg(test)]
mod u3_proc_macro_docs_tests;
#[cfg(test)]
mod unsafe_attributes_tests;
#[cfg(test)]
mod unsafe_extern_blocks_tests;
#[cfg(test)]
mod unused_import_tests;

use std::sync::Arc;

use rover_test_harness::corpus;
use rover_test_harness::json_runner::CorpusRunner;

/// The test binary running the tests of a Kotlin test file.
pub fn binary_of(kotlin: &str) -> &'static str {
    let path = kotlin.split_once("/org/").map_or(kotlin, |(_, rest)| rest);
    if path.starts_with("rust/lang/core/lexer/") || path.starts_with("rust/lang/core/parser/") {
        "syntax"
    } else if path.starts_with("rust/cargo/") {
        "cargo"
    } else if path.starts_with("rust/toml/") {
        "toml"
    } else if path.starts_with("rust/lang/") || path.starts_with("rust/stdext/") {
        "core"
    } else {
        "ide"
    }
}

fn select_syntax(kotlin: &str) -> bool {
    binary_of(kotlin) == "syntax"
}

fn select_cargo(kotlin: &str) -> bool {
    binary_of(kotlin) == "cargo"
}

fn select_core(kotlin: &str) -> bool {
    binary_of(kotlin) == "core"
}

fn select_ide(kotlin: &str) -> bool {
    binary_of(kotlin) == "ide"
}

fn select_toml(kotlin: &str) -> bool {
    binary_of(kotlin) == "toml"
}

/// Registers the hand ports of the test methods that are not fully literal.
pub fn register_ported(runner: &mut CorpusRunner) {
    cargo::register(runner);
    core::register(runner);
    ide::register(runner);
    toml::register(runner);
    runconfig::register(runner);
    slow_tests::register(runner);
    performance_tests::register(runner);
    toolchain_dependent::register(runner);
}

/// The `main` of the test binary `binary`.
pub fn corpus_main(binary: &str) {
    let select = match binary {
        "syntax" => select_syntax,
        "cargo" => select_cargo,
        "core" => select_core,
        "ide" => select_ide,
        "toml" => select_toml,
        other => panic!("unknown test binary `{other}`"),
    };
    corpus::corpus_main_with(
        binary,
        select,
        Arc::new(engine::RoverEngine::new()),
        register_ported,
    );
}

#[cfg(test)]
mod tests {
    use rover_test_harness::hooks::UnwiredEngine;
    use rover_test_harness::json_runner::{CorpusFile, corpus_files, ported_name};
    use rustc_hash::FxHashSet;

    use super::*;

    #[test]
    fn ported_tests_match_corpus_methods() {
        let mut runner = CorpusRunner::new(Arc::new(UnwiredEngine));
        register_ported(&mut runner);
        let mut methods = FxHashSet::default();
        for path in corpus_files() {
            let file = CorpusFile::load(&path);
            for method in &file.methods {
                methods.insert((file.class.clone(), ported_name(&method.name)));
                methods.insert((file.class.clone(), method.name.clone()));
            }
        }
        let mut unknown: Vec<_> = runner
            .ported_methods()
            .filter(|&(class, name)| !methods.contains(&(class.to_owned(), name.to_owned())))
            .collect();
        unknown.sort_unstable();
        assert!(unknown.is_empty(), "no such corpus methods: {unknown:?}");
    }

    #[test]
    fn binaries_partition_by_area() {
        assert_eq!(
            binary_of("src/test/kotlin/org/rust/lang/core/parser/RsCompleteParsingTestCase.kt"),
            "syntax"
        );
        assert_eq!(
            binary_of("src/test/kotlin/org/rust/lang/core/resolve/RsResolveTest.kt"),
            "core"
        );
        assert_eq!(binary_of("src/test/kotlin/org/rust/cargo/X.kt"), "cargo");
        assert_eq!(binary_of("src/test/kotlin/org/rust/toml/X.kt"), "toml");
        assert_eq!(binary_of("src/test/kotlin/org/rust/ide/X.kt"), "ide");
        assert_eq!(
            binary_of("debugger/src/test/kotlin/org/rust/debugger/X.kt"),
            "ide"
        );
    }
}
