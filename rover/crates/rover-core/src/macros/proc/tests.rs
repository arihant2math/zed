#![cfg(unix)]

use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use indexmap::IndexMap;
use rover_base::stdext::HashCode;
use rover_cargo::project::workspace::ProcMacroArtifact;
use rover_syntax::parser::create_rust_psi_builder;
use serde_json::json;

use super::*;
use crate::macros::range_map::{MappedText, MappedTextRange, RangeMap};
use crate::macros::tt::{Ident, Leaf, Subtree, TokenTree, TokenTreeParserExt};

/// A fake proc macro server: an identity macro (it returns the macro body as is) that also
/// reacts to a few magic macro names.
const IDENTITY_SERVER: &str = r#"
while IFS= read -r line; do
    case "$line" in
        *ApiVersionCheck*)
            printf 'output printed by a proc macro\n{"ApiVersionCheck":%s}\n' "${VERSION:-2}"
            ;;
        *'"macro_name":"panic"'*)
            printf '{"ExpandMacro":{"Err":"proc macro panicked"}}\n'
            ;;
        *'"macro_name":"exit"'*)
            exit 3
            ;;
        *'"macro_name":"crash_once"'*)
            if [ ! -e "$STATE/crashed" ]; then
                touch "$STATE/crashed"
                exit 7
            fi
            printf '%s\n' "$line" | sed 's/^{"ExpandMacro":{"macro_body":\(.*\),"macro_name".*$/{"ExpandMacro":{"Ok":\1}}/'
            ;;
        *'"macro_name":"sleep"'*)
            exec sleep 5
            ;;
        *'"macro_name":"env"'*)
            printf '%s\n' "$line" > "$STATE/request.json"
            printf '{"ExpandMacro":{"Ok":{"subtree":[4294967295,4294967295,0,0,1],"ident":[4294967295,0],"token_tree":[3],"text":["%s"]}}}\n' "$$"
            ;;
        *)
            printf 'println!\n'
            printf '%s\n' "$line" | sed 's/^{"ExpandMacro":{"macro_body":\(.*\),"macro_name".*$/{"ExpandMacro":{"Ok":\1}}/'
            ;;
    esac
done
"#;

fn server_with(
    needs_version_check: bool,
    env: &[(&str, &str)],
) -> (ProcMacroServerPool, tempfile::TempDir) {
    let state = tempfile::tempdir().unwrap();
    let state_path = state.path().to_path_buf();
    let env: Vec<(String, String)> = env
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    let pool = ProcMacroServerPool::with_command(needs_version_check, move || {
        let mut command = Command::new("sh");
        command
            .arg("-c")
            .arg(IDENTITY_SERVER)
            .env("STATE", &state_path);
        command.envs(env.iter().map(|(k, v)| (k, v)));
        command
    });
    (pool, state)
}

fn expander(pool: ProcMacroServerPool, timeout: Duration) -> ProcMacroExpander {
    ProcMacroExpander::new(None, Some(Arc::new(pool)), timeout)
}

fn body(code: &str) -> Subtree {
    create_rust_psi_builder(code).parse_subtree(0, 0).subtree
}

fn expand(
    expander: &ProcMacroExpander,
    name: &str,
    code: &str,
) -> Result<Subtree, ProcMacroExpansionError> {
    expander.expand_macro_as_tt_with_err(&body(code), None, name, "/lib.so", &IndexMap::new())
}

#[test]
fn version_check_skips_proc_macro_output() {
    let (pool, _state) = server_with(true, &[]);
    assert_eq!(
        pool.request_expander_version().unwrap(),
        ProMacroExpanderVersion::EncodeCloseSpanVersion
    );
    let (pool, _state) = server_with(true, &[("VERSION", "1")]);
    assert_eq!(
        pool.request_expander_version().unwrap(),
        ProMacroExpanderVersion::VersionCheckVersion
    );
    let (pool, _state) = server_with(false, &[("VERSION", "1")]);
    assert_eq!(
        pool.request_expander_version().unwrap(),
        ProMacroExpanderVersion::NoVersionCheckVersion
    );
}

#[test]
fn unknown_version_is_reported() {
    let (pool, _state) = server_with(true, &[("VERSION", "42")]);
    let expander = expander(pool, Duration::from_secs(10));
    assert_eq!(
        expand(&expander, "identity", "a"),
        Err(ProcMacroExpansionError::UnsupportedExpanderVersion(42))
    );
}

#[test]
fn expands_token_trees() {
    for needs_version_check in [false, true] {
        let (pool, _state) = server_with(needs_version_check, &[]);
        let expander = expander(pool, Duration::from_secs(10));
        let code = "struct S { a: Vec<u8>, b: [(); 2] }";
        assert_eq!(expand(&expander, "identity", code), Ok(body(code)));
        // The process is reused
        assert_eq!(expand(&expander, "identity", "x"), Ok(body("x")));
    }
}

#[test]
fn server_side_panic() {
    let (pool, _state) = server_with(true, &[]);
    let expander = expander(pool, Duration::from_secs(10));
    assert_eq!(
        expand(&expander, "panic", "a"),
        Err(ProcMacroExpansionError::ServerSideError(
            "proc macro panicked".to_owned()
        ))
    );
    assert_eq!(expand(&expander, "identity", "a"), Ok(body("a")));
}

#[test]
fn respawns_crashed_process() {
    let (pool, _state) = server_with(true, &[]);
    let expander = expander(pool, Duration::from_secs(10));
    assert_eq!(
        expand(&expander, "exit", "a"),
        Err(ProcMacroExpansionError::ProcessAborted(3))
    );
    assert_eq!(
        expand(&expander, "crash_once", "a"),
        Err(ProcMacroExpansionError::ProcessAborted(7))
    );
    assert_eq!(expand(&expander, "crash_once", "b"), Ok(body("b")));
}

#[test]
fn request_timeout_kills_the_process() {
    let (pool, _state) = server_with(false, &[]);
    let expander = expander(pool, Duration::from_millis(300));
    let start = Instant::now();
    assert_eq!(
        expand(&expander, "sleep", "a"),
        Err(ProcMacroExpansionError::Timeout(300))
    );
    assert!(start.elapsed() < Duration::from_secs(4));
    assert_eq!(expand(&expander, "identity", "a"), Ok(body("a")));
}

#[test]
fn missing_executable() {
    let pool =
        ProcMacroServerPool::with_command(true, || Command::new("/nonexistent/proc-macro-srv"));
    let expander = expander(pool, Duration::from_secs(1));
    assert_eq!(
        expand(&expander, "identity", "a"),
        Err(ProcMacroExpansionError::CantRunExpander)
    );
    let no_server = ProcMacroExpander::new(None, None, Duration::from_secs(1));
    assert!(matches!(
        expand(&no_server, "identity", "a"),
        Err(ProcMacroExpansionError::ExecutableNotFound
            | ProcMacroExpansionError::ProcMacroExpansionIsDisabled)
    ));
}

#[test]
fn parallel_requests_use_a_bounded_pool() {
    let (pool, _state) = server_with(true, &[]);
    let expander = Arc::new(expander(pool, Duration::from_secs(20)));
    let pids: Vec<String> = thread::scope(|scope| {
        let handles: Vec<_> = (0..12)
            .map(|_| {
                let expander = expander.clone();
                scope.spawn(move || {
                    let expansion = expand(&expander, "env", "a").unwrap();
                    let [TokenTree::Leaf(Leaf::Ident(Ident { text, .. }))] =
                        expansion.token_trees.as_slice()
                    else {
                        panic!("unexpected expansion {expansion:?}");
                    };
                    text.to_string()
                })
            })
            .collect();
        handles.into_iter().map(|it| it.join().unwrap()).collect()
    });
    let mut distinct = pids.clone();
    distinct.sort();
    distinct.dedup();
    assert_eq!(pids.len(), 12);
    assert!(!distinct.is_empty() && distinct.len() <= 4, "{distinct:?}");
}

#[test]
fn expand_macro_request_payload() {
    let (pool, state) = server_with(true, &[]);
    let expander = expander(pool, Duration::from_secs(10));
    let env = IndexMap::from([
        ("CARGO_PKG_NAME".to_owned(), "foo".to_owned()),
        ("CARGO_MANIFEST_DIR".to_owned(), "/foo".to_owned()),
    ]);
    expander
        .expand_macro_as_tt_with_err(&body("a"), Some(&body("b")), "env", "/lib.so", &env)
        .unwrap();
    let request: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(state.path().join("request.json")).unwrap())
            .unwrap();
    assert_eq!(
        request,
        json!({
            "ExpandMacro": {
                "macro_body": {
                    "subtree": [4294967295u32, 4294967295u32, 0, 0, 1],
                    "literal": [],
                    "punct": [],
                    "ident": [0, 0],
                    "token_tree": [3],
                    "text": ["a"]
                },
                "macro_name": "env",
                "attributes": {
                    "subtree": [4294967295u32, 4294967295u32, 0, 0, 1],
                    "literal": [],
                    "punct": [],
                    "ident": [0, 0],
                    "token_tree": [3],
                    "text": ["b"]
                },
                "lib": "/lib.so",
                "env": [["CARGO_PKG_NAME", "foo"], ["CARGO_MANIFEST_DIR", "/foo"]],
                "current_dir": "/foo"
            }
        })
    );
}

#[test]
fn expands_text_with_mapping_to_call_body() {
    let (pool, _state) = server_with(true, &[]);
    let expander = expander(pool, Duration::from_secs(10));
    let def = RsProcMacroData {
        name: "identity".into(),
        artifact: ProcMacroArtifact {
            path: PathBuf::from("/lib.so"),
            hash: HashCode::compute("lib"),
        },
    };
    // The item is at offset 100 of the call body
    let item = "fn foo() {}";
    let ranges = RangeMap::from_range(MappedTextRange::new(100, 0, item.len() as u32));
    let (text, ranges) = expander
        .expand_lowered_macro_as_text_with_err(
            &def,
            create_rust_psi_builder(item),
            &ranges,
            None,
            &IndexMap::new(),
        )
        .unwrap();
    assert_eq!(text, item);
    assert_eq!(
        ranges,
        RangeMap::from_range(MappedTextRange::new(100, 0, item.len() as u32))
    );

    // Attribute macros receive the attribute separately; the identity macro returns the item
    let attr = MappedText::single("bar".to_owned(), 50);
    let (text, mapped) = expander
        .expand_lowered_macro_as_text_with_err(
            &def,
            create_rust_psi_builder(item),
            &RangeMap::from_range(MappedTextRange::new(100, 0, item.len() as u32)),
            Some(&attr),
            &IndexMap::new(),
        )
        .unwrap();
    assert_eq!(text, item);
    assert_eq!(
        mapped,
        RangeMap::from_range(MappedTextRange::new(100, 0, item.len() as u32))
    );
}
