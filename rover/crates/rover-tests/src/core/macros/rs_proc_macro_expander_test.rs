//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/macros/proc/RsProcMacroExpanderTest.kt

use std::path::{Path, PathBuf};
use std::sync::Arc;

use indexmap::IndexMap;
use rover_base::openapiext::rs_path_manager::RsPathManager;
use rover_cargo::util::toolchain_util::ToolchainUtilStrExt;
use rover_core::macros::errors::macro_expansion_error::{
    MacroExpansionError, MacroExpansionErrorDataInputExt, MacroExpansionErrorDataOutputExt,
};
use rover_core::macros::proc::proc_macro_expander::{ProcMacroExpander, ProcMacroExpansionError};
use rover_core::macros::proc::proc_macro_server_pool::ProcMacroServerPool;
use rover_core::macros::tt::{Delimiter, Leaf, Subtree, TokenTree, TokenTreeParserExt};
use rover_syntax::parser::create_rust_psi_builder;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::register_ported;
use rover_test_harness::stdlib_cache::TEST_PROC_MACROS;
use rover_test_harness::toolchain::toolchain;
use rover_test_harness::util::{single_project, workspace_or_fail};

const CLASS: &str = "RsProcMacroExpanderTest";

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(
        runner,
        "RsProcMacroExpanderTest",
        [
            test,
            test_cantrunexpander_error,
            test_executablenotfound_error,
            test_procmacroexpansionisdisabled_error_1,
            test_procmacroexpansionisdisabled_error_2,
        ]
    );
    runner.register_skip_reason(CLASS, |_| {
        (RsPathManager::native_helper(false).is_none() && std::env::var_os("CI").is_none())
            .then(|| "no native-helper executable".to_owned())
    });
}

/// `project.createRustPsiBuilder(text).parseSubtree().subtree`.
fn parse_subtree(text: &str) -> Subtree {
    create_rust_psi_builder(text).parse_subtree(0, 0).subtree
}

fn discard_ids(tree: &TokenTree) -> TokenTree {
    match tree {
        TokenTree::Leaf(leaf) => TokenTree::Leaf(discard_leaf_ids(leaf)),
        TokenTree::Subtree(subtree) => TokenTree::Subtree(discard_subtree_ids(subtree)),
    }
}

fn discard_subtree_ids(subtree: &Subtree) -> Subtree {
    Subtree::new(
        subtree.delimiter.map(|it| Delimiter { id: -1, ..it }),
        subtree.token_trees.iter().map(discard_ids).collect(),
    )
}

fn discard_leaf_ids(leaf: &Leaf) -> Leaf {
    match leaf {
        Leaf::Ident(it) => {
            let mut it = it.clone();
            it.id = -1;
            Leaf::Ident(it)
        }
        Leaf::Literal(it) => {
            let mut it = it.clone();
            it.id = -1;
            Leaf::Literal(it)
        }
        Leaf::Punct(it) => {
            let mut it = *it;
            it.id = -1;
            Leaf::Punct(it)
        }
    }
}

#[track_caller]
fn check_expanded_as_is(expander: &ProcMacroExpander, lib: &str, name: &str, body: &str) {
    check_expansion(expander, lib, name, body, body, &IndexMap::new(), true);
}

#[track_caller]
fn check_expansion(
    expander: &ProcMacroExpander,
    lib: &str,
    name: &str,
    macro_call: &str,
    expected: &str,
    env: &IndexMap<String, String>,
    check_token_ids: bool,
) {
    let macro_call_subtree = parse_subtree(macro_call);
    let expansion_tt_with_ids = expander
        .expand_macro_as_tt_with_err(&macro_call_subtree, None, name, lib, env)
        .unwrap_or_else(|err| panic!("Expanded with error: {err}"));
    let expected_tt_with_ids = parse_subtree(expected);
    let (expected_tt, expansion_tt) = if check_token_ids {
        (expected_tt_with_ids, expansion_tt_with_ids)
    } else {
        (
            discard_subtree_ids(&expected_tt_with_ids),
            discard_subtree_ids(&expansion_tt_with_ids),
        )
    };
    assert_eq!(
        expected_tt.to_debug_string(),
        expansion_tt.to_debug_string()
    );
}

#[track_caller]
fn check_error(
    expander: &ProcMacroExpander,
    is_expected: fn(&ProcMacroExpansionError) -> bool,
    expected: &str,
    lib: &str,
    name: &str,
    macro_call: &str,
) {
    let result = expander.expand_macro_as_tt_with_err(
        &parse_subtree(macro_call),
        None,
        name,
        lib,
        &IndexMap::new(),
    );
    let origin_error = match &result {
        Err(err) if is_expected(err) => MacroExpansionError::Proc(err.clone()),
        _ => panic!("Expected error {expected}, got result {result:?}"),
    };

    let mut bytes = Vec::new();
    bytes
        .write_macro_expansion_error(&origin_error)
        .expect("the error is written");
    let restored_error = bytes
        .as_slice()
        .read_macro_expansion_error()
        .expect("the error is read");
    assert_eq!(origin_error, restored_error);
}

macro_rules! check_error {
    ($expander:expr, $variant:ident, $lib:expr, $name:expr, $macro_call:expr) => {
        check_error(
            $expander,
            |it| matches!(it, ProcMacroExpansionError::$variant { .. }),
            stringify!($variant),
            $lib,
            $name,
            $macro_call,
        )
    };
}

fn test(ctx: &MethodContext<'_>) {
    ctx.run(|fixture| {
        let cargo_project = single_project(&**fixture.cargo_projects().service());
        let workspace = workspace_or_fail(&cargo_project);
        let pkg = workspace
            .packages()
            .find(|it| it.name() == TEST_PROC_MACROS)
            .expect("the test-proc-macros package");
        let lib = pkg
            .proc_macro_artifact()
            .map(|it| it.path.to_string_lossy().into_owned())
            .unwrap_or_else(|| {
                panic!(
                    "Procedural macro artifact is not found. This most likely means a compilation failure"
                )
            });
        let toolchain = toolchain().expect("Toolchain is not available");
        let expander_executable = cargo_project
            .proc_macro_expander_path()
            .expect("proc macro expander is not found");
        let needs_version_check = cargo_project
            .rustc_info()
            .and_then(|it| it.version.as_ref())
            .is_some_and(|it| it.semver >= "1.70.0".parse_semver());
        let server = ProcMacroServerPool::new(
            toolchain.clone(),
            needs_version_check,
            expander_executable.as_std_path().to_path_buf(),
        );
        let expander = ProcMacroExpander::new(
            Some(toolchain),
            Some(Arc::new(server)),
            ProcMacroExpander::DEFAULT_TIMEOUT,
        );
        let lib = lib.as_str();
        let expander = &expander;

        check_expanded_as_is(expander, lib, "function_like_as_is", "");
        check_expanded_as_is(expander, lib, "function_like_as_is", ".");
        check_expanded_as_is(expander, lib, "function_like_as_is", "..");
        check_expanded_as_is(expander, lib, "function_like_as_is", "fn foo() {}");
        check_expanded_as_is(expander, lib, "function_like_as_is", "\"Привет\"");
        check_expansion(
            expander,
            lib,
            "function_like_read_env_var",
            "",
            "\"foo value\"",
            &IndexMap::from([("FOO_ENV_VAR".to_owned(), "foo value".to_owned())]),
            false,
        );
        check_expanded_as_is(expander, lib, "function_like_do_println", "");
        check_expanded_as_is(expander, lib, "function_like_do_eprintln", "");
        check_error!(expander, ServerSideError, lib, "function_like_do_panic", "");
        check_error!(expander, ServerSideError, lib, "unknown_macro", "");
        check_error!(expander, Timeout, lib, "function_like_wait_100_seconds", "");
        check_error!(expander, ProcessAborted, lib, "function_like_process_exit", "");
        check_error!(expander, ProcessAborted, lib, "function_like_process_abort", "");
        check_error!(
            expander,
            ProcessAborted,
            lib,
            "function_like_do_brace_println_and_process_exit",
            ""
        );
        check_error!(expander, IoExceptionThrown, lib, "function_like_do_println_braces", "");
        check_error!(
            expander,
            IoExceptionThrown,
            lib,
            "function_like_do_println_text_in_braces",
            ""
        );
        check_expanded_as_is(expander, lib, "function_like_as_is", "");
    });
}

fn test_cantrunexpander_error(ctx: &MethodContext<'_>) {
    ctx.run(|_| {
        let toolchain = toolchain().expect("the project has a toolchain");
        let non_existing_file = PathBuf::from("/non/existing/file");
        assert!(!Path::new(&non_existing_file).exists());
        let invalid_server = ProcMacroServerPool::new(toolchain.clone(), true, non_existing_file);
        let expander = ProcMacroExpander::new(
            Some(toolchain),
            Some(Arc::new(invalid_server)),
            ProcMacroExpander::DEFAULT_TIMEOUT,
        );
        check_error!(&expander, CantRunExpander, "", "", "");
    });
}

/// `ProcMacroExpander.new(project, server = null)`.
fn expander_without_server() -> ProcMacroExpander {
    ProcMacroExpander::new(toolchain(), None, ProcMacroExpander::DEFAULT_TIMEOUT)
}

fn test_executablenotfound_error(ctx: &MethodContext<'_>) {
    ctx.run(|_| {
        check_error!(&expander_without_server(), ExecutableNotFound, "", "", "");
    });
}

fn test_procmacroexpansionisdisabled_error_1(ctx: &MethodContext<'_>) {
    ctx.run(|_| {
        check_error!(
            &expander_without_server(),
            ProcMacroExpansionIsDisabled,
            "",
            "",
            ""
        );
    });
}

fn test_procmacroexpansionisdisabled_error_2(ctx: &MethodContext<'_>) {
    ctx.run(|_| {
        check_error!(
            &expander_without_server(),
            ProcMacroExpansionIsDisabled,
            "",
            "",
            ""
        );
    });
}
