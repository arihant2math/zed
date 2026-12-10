#![cfg(unix)]

use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use indexmap::IndexMap;
use rover_base::notifications::{NotificationSeverity, RecordingNotificationSink};
use rover_base::stdext::HashCode;
use rover_cargo::project::workspace::ProcMacroArtifact;
use rover_syntax::parser::create_rust_psi_builder;
use serde_json::json;

use super::*;
use crate::macros::expansion_dependencies::{ProcMacroCallSite, record_dependencies};
use crate::macros::range_map::{MappedText, MappedTextRange, RangeMap, StickTo};
use crate::macros::tt::{
    FlatTree, Ident, Leaf, MappedSubtree, SpanReader, Subtree, TokenTree, TokenTreeParserExt,
};

/// A fake proc macro server: an identity macro (it returns the macro body as is) that also
/// reacts to a few magic macro names.
const IDENTITY_SERVER: &str = r#"
while IFS= read -r line; do
    case "$line" in
        *ApiVersionCheck*)
            printf 'output printed by a proc macro\n{"ApiVersionCheck":%s}\n' "${VERSION:-2}"
            ;;
        *'"SetConfig"'*)
            printf '%s\n' "$line" >> "$STATE/config"
            printf '{"SetConfig":{"span_mode":"%s"}}\n' "${SPAN_MODE:-RustAnalyzer}"
            ;;
        *'"macro_name":"identity_extended"'*)
            printf '%s\n' "$line" | sed 's/^{"ExpandMacro":{"macro_body":\(.*\),"macro_name".*"span_data_table":\(\[[^]]*\]\).*$/{"ExpandMacroExtended":{"Ok":{"tree":\1,"span_data_table":\2}}}/'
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
            printf '{"ExpandMacro":{"Ok":{"subtree":[4294967295,4294967295,0,0,1],"ident":[4294967295,0,0],"token_tree":[3],"text":["%s"]}}}\n' "$$"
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
    // All requests for the same library are served by the same process
    assert_eq!(distinct.len(), 1, "{distinct:?}");
}

#[test]
fn requests_for_different_libraries_use_a_bounded_pool() {
    let (pool, _state) = server_with(true, &[]);
    let expander = Arc::new(expander(pool, Duration::from_secs(20)));
    let pids: Vec<(usize, String)> = thread::scope(|scope| {
        let handles: Vec<_> = (0..24)
            .map(|index| {
                let expander = expander.clone();
                scope.spawn(move || {
                    let lib = format!("/lib{}.so", index % 6);
                    let expansion = expander
                        .expand_macro_as_tt_with_err(
                            &body("a"),
                            None,
                            "env",
                            &lib,
                            &IndexMap::new(),
                        )
                        .unwrap();
                    let [TokenTree::Leaf(Leaf::Ident(Ident { text, .. }))] =
                        expansion.token_trees.as_slice()
                    else {
                        panic!("unexpected expansion {expansion:?}");
                    };
                    (index % 6, text.to_string())
                })
            })
            .collect();
        handles.into_iter().map(|it| it.join().unwrap()).collect()
    });
    let mut distinct: Vec<&String> = pids.iter().map(|(_, pid)| pid).collect();
    distinct.sort();
    distinct.dedup();
    assert!(!distinct.is_empty() && distinct.len() <= 4, "{distinct:?}");
    for lib in 0..6 {
        let mut lib_pids: Vec<&String> = pids
            .iter()
            .filter(|(it, _)| *it == lib)
            .map(|(_, pid)| pid)
            .collect();
        lib_pids.dedup();
        assert_eq!(lib_pids.len(), 1, "{lib_pids:?}");
    }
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
    for (version, name) in [
        ("2", "identity"),
        ("4", "identity"),
        ("6", "identity"),
        ("6", "identity_extended"),
    ] {
        expands_text_with_mapping_to_call_body_with(version, name);
    }
}

fn expands_text_with_mapping_to_call_body_with(version: &str, name: &str) {
    let (pool, _state) = server_with(true, &[("VERSION", version)]);
    let expander = expander(pool, Duration::from_secs(10));
    let def = RsProcMacroData {
        name: name.into(),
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

const VERSIONS: [(u32, ProMacroExpanderVersion); 5] = [
    (2, ProMacroExpanderVersion::EncodeCloseSpanVersion),
    (3, ProMacroExpanderVersion::HasGlobalSpans),
    (4, ProMacroExpanderVersion::RustAnalyzerSpanSupport),
    (5, ProMacroExpanderVersion::ExtendedLeafData),
    (6, ProMacroExpanderVersion::HashedAstId),
];

#[test]
fn negotiates_api_versions() {
    let code = r##"#[derive(serde::Serialize)] struct Config { r#type: u16, s: &'static str = r#"a"#, n: 1_u8 }"##;
    for (number, version) in VERSIONS {
        let (pool, state) = server_with(true, &[("VERSION", &number.to_string())]);
        assert_eq!(pool.request_expander_version().unwrap(), version);
        let expander = expander(pool, Duration::from_secs(10));
        let mut names = vec!["identity"];
        if version.span_mode() == SpanMode::RustAnalyzer {
            names.push("identity_extended");
        }
        for name in names {
            assert_eq!(
                expand(&expander, name, code),
                Ok(body(code)),
                "v{number} {name}"
            );
            assert_eq!(
                expand(&expander, name, "x"),
                Ok(body("x")),
                "v{number} {name}"
            );
        }
        // The span mode is configured once per process
        let config = std::fs::read_to_string(state.path().join("config")).unwrap_or_default();
        match version.span_mode() {
            SpanMode::RustAnalyzer => {
                assert_eq!(config, "{\"SetConfig\":{\"span_mode\":\"RustAnalyzer\"}}\n")
            }
            SpanMode::Id => assert_eq!(config, ""),
        }
    }
}

#[test]
fn rejected_span_mode_kills_the_process() {
    let (pool, state) = server_with(true, &[("VERSION", "6"), ("SPAN_MODE", "Id")]);
    let expander = expander(pool, Duration::from_secs(10));
    assert_eq!(
        expand(&expander, "identity", "a"),
        Err(ProcMacroExpansionError::IoExceptionThrown)
    );
    assert_eq!(
        expand(&expander, "identity", "a"),
        Err(ProcMacroExpansionError::IoExceptionThrown)
    );
    let config = std::fs::read_to_string(state.path().join("config")).unwrap();
    assert_eq!(config.lines().count(), 2);
}

#[test]
fn unsupported_future_version_is_notified_once() {
    let (pool, _state) = server_with(true, &[("VERSION", "7")]);
    let notifications = Arc::new(RecordingNotificationSink::default());
    let expander =
        expander(pool, Duration::from_secs(10)).with_notifications(notifications.clone());
    for _ in 0..2 {
        assert_eq!(
            expand(&expander, "identity", "a"),
            Err(ProcMacroExpansionError::UnsupportedExpanderVersion(7))
        );
    }
    let notifications = notifications.take();
    assert_eq!(notifications.len(), 1, "{notifications:?}");
    assert_eq!(notifications[0].severity, NotificationSeverity::Warning);
    assert_eq!(
        notifications[0].title,
        "Procedural macros can't be expanded"
    );
    assert!(
        notifications[0].content.contains("protocol version 7")
            && notifications[0].content.contains("supported version 6"),
        "{}",
        notifications[0].content
    );
}

#[test]
fn rust_analyzer_span_mode_request_payload() {
    let (pool, state) = server_with(true, &[("VERSION", "6")]);
    let expander = expander(pool, Duration::from_secs(10));
    let env = IndexMap::from([("OUT_DIR".to_owned(), "/target/out".to_owned())]);
    expander
        .expand_macro_as_tt_with_err(&body("a"), Some(&body("b")), "env", "/lib.so", &env)
        .unwrap();
    let request: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(state.path().join("request.json")).unwrap())
            .unwrap();
    // Span 0 is the call site, 1 the invisible delimiters, 2 the token with id 0
    assert_eq!(
        request,
        json!({
            "ExpandMacro": {
                "macro_body": {
                    "subtree": [1, 1, 0, 0, 1],
                    "literal": [],
                    "punct": [],
                    "ident": [2, 0, 0],
                    "token_tree": [3],
                    "text": ["a"]
                },
                "macro_name": "env",
                "attributes": {
                    "subtree": [1, 1, 0, 0, 1],
                    "literal": [],
                    "punct": [],
                    "ident": [2, 0, 0],
                    "token_tree": [3],
                    "text": ["b"]
                },
                "lib": "/lib.so",
                "env": [["OUT_DIR", "/target/out"]],
                "current_dir": null,
                "has_global_spans": {"def_site": 0, "call_site": 0, "mixed_site": 0},
                "span_data_table": [0, 0, 0, 0, 0, 0, 0, 1, 1, 0, 0, 0, 2, 2, 0]
            }
        })
    );
}

#[test]
fn span_data_table_maps_spans_by_source_range() {
    let code = "fn foo(a: u8) {}";
    let MappedSubtree { subtree, token_map } = create_rust_psi_builder(code).parse_subtree(0, 0);
    let version = ProMacroExpanderVersion::HashedAstId;
    let mut table = SpanDataTable::new(Some(&token_map));
    let mut flat = FlatTree::from_subtree_with_spans(&subtree, version, &mut table);
    let request_spans = SpanData::deserialize_all(&table.serialize());
    let span_range = |index: u32| {
        let span = request_spans[index as usize];
        (span.start, span.end)
    };

    // Idents are written breadth-first: `fn`, `foo`, `a`, `u8`
    assert_eq!(span_range(flat.ident[3]), (3, 6));
    assert_eq!(span_range(flat.ident[9]), (10, 12));
    // `(` and `)` of the parameter list
    assert_eq!(span_range(flat.subtree[5]), (6, 7));
    assert_eq!(span_range(flat.subtree[6]), (12, 13));
    // The call site is past the end of the input
    assert_eq!(span_range(table.call_site()), (17, 17));
    assert_eq!(
        flat.to_token_tree_with_spans(version, &table).unwrap(),
        subtree
    );

    // The proc macro joined `fn foo` and re-resolved `u8` at another syntax context
    let mut response_spans = request_spans.clone();
    let joined = response_spans.len() as u32;
    response_spans.push(SpanData {
        start: 0,
        end: 6,
        ..request_spans[0]
    });
    let resolved = response_spans.len() as u32;
    response_spans.push(SpanData {
        ctx: 42,
        ..request_spans[flat.ident[9] as usize]
    });
    flat.ident[3] = joined;
    flat.ident[9] = resolved;
    let response = SpanData::serialize_all(response_spans);
    let reader = table.with_response_spans(&response);
    assert_eq!(reader.read_span(joined), -1);
    assert_eq!(reader.read_span(table.call_site()), -1);
    assert_eq!(reader.read_span(u32::MAX), -1);
    let expansion = flat.to_token_tree_with_spans(version, &reader).unwrap();
    let ids = |subtree: &Subtree| -> Vec<i32> {
        let mut ids = Vec::new();
        collect_ids(subtree, &mut ids);
        ids
    };
    let mut expected = ids(&subtree);
    // `foo` is unmapped, `u8` keeps its id
    let foo = expected[2];
    expected[2] = -1;
    assert_ne!(foo, -1);
    assert_eq!(ids(&expansion), expected);
}

fn collect_ids(subtree: &Subtree, ids: &mut Vec<i32>) {
    ids.push(subtree.delimiter.map_or(-1, |it| it.id));
    for tt in &subtree.token_trees {
        match tt {
            TokenTree::Leaf(leaf) => ids.push(leaf.id()),
            TokenTree::Subtree(subtree) => collect_ids(subtree, ids),
        }
    }
}

const TEST_PROC_MACROS: &str = r##"
extern crate proc_macro;
use proc_macro::{Delimiter, Group, Literal, TokenStream, TokenTree};

#[proc_macro_derive(Describe)]
pub fn derive_describe(input: TokenStream) -> TokenStream {
    let mut tokens = input.into_iter();
    let name = loop {
        match tokens.next() {
            Some(TokenTree::Ident(ident)) if ident.to_string() == "struct" => {
                break tokens.next().unwrap();
            }
            Some(_) => {}
            None => panic!("no struct"),
        }
    };
    let mut out: TokenStream = "impl Describe for".parse().unwrap();
    out.extend([name]);
    out.extend("{ fn describe() -> &'static str { \"described\" } }".parse::<TokenStream>());
    out
}

#[proc_macro_attribute]
pub fn main(_attr: TokenStream, item: TokenStream) -> TokenStream {
    let mut tokens: Vec<TokenTree> = item.into_iter().collect();
    let Some(TokenTree::Group(body)) = tokens.pop() else { panic!("no body") };
    let mut out: TokenStream = tokens
        .into_iter()
        .filter(|it| it.to_string() != "async")
        .collect();
    let mut block: TokenStream = "async".parse().unwrap();
    block.extend([TokenTree::Group(body)]);
    let mut call: TokenStream = "block_on".parse().unwrap();
    call.extend([TokenTree::Group(Group::new(Delimiter::Parenthesis, block))]);
    out.extend([TokenTree::Group(Group::new(Delimiter::Brace, call))]);
    out
}

#[proc_macro]
pub fn location(input: TokenStream) -> TokenStream {
    let span = input.into_iter().next().unwrap().span();
    let file = span.local_file().map(|it| it.display().to_string());
    let location = format!("{file:?} {}:{} {:?}", span.line(), span.column(), span.source_text());
    TokenStream::from(TokenTree::Literal(Literal::string(&location)))
}

static REGISTERED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

#[proc_macro_attribute]
pub fn register(attr: TokenStream, item: TokenStream) -> TokenStream {
    REGISTERED.lock().unwrap().push(attr.to_string());
    item
}

#[proc_macro]
pub fn registered(_input: TokenStream) -> TokenStream {
    let registered = REGISTERED.lock().unwrap().join(",");
    TokenStream::from(TokenTree::Literal(Literal::string(&registered)))
}

#[proc_macro]
pub fn build_info(_input: TokenStream) -> TokenStream {
    let var = |name: &str| std::env::var(name).unwrap_or_else(|_| "<unset>".to_owned());
    let mut out = TokenStream::new();
    for value in [var("OUT_DIR"), var("BUILD_SCRIPT_VAR")] {
        out.extend([TokenTree::Literal(Literal::string(&value))]);
    }
    out
}
"##;

/// The `rust-analyzer-proc-macro-srv` of the active toolchain together with the
/// [`TEST_PROC_MACROS`] library compiled by its rustc, if the toolchain ships the server.
fn real_proc_macro_server() -> Option<(ProcMacroServerPool, PathBuf, tempfile::TempDir)> {
    real_proc_macro_server_with(ProtocolFormat::JsonLegacy)
}

fn real_proc_macro_server_with(
    protocol: ProtocolFormat,
) -> Option<(ProcMacroServerPool, PathBuf, tempfile::TempDir)> {
    let sysroot = Command::new("rustc")
        .args(["--print", "sysroot"])
        .output()
        .ok()?;
    let sysroot = PathBuf::from(String::from_utf8(sysroot.stdout).ok()?.trim());
    let server = sysroot.join("libexec").join("rust-analyzer-proc-macro-srv");
    if !server.is_file() {
        return None;
    }
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("lib.rs"), TEST_PROC_MACROS).unwrap();
    let lib = dir.path().join("libtest_proc_macros.so");
    let status = Command::new("rustc")
        .args(["--crate-type", "proc-macro", "--edition", "2021"])
        .args(["--crate-name", "test_proc_macros"])
        .arg(dir.path().join("lib.rs"))
        .arg("-o")
        .arg(&lib)
        .status()
        .unwrap();
    assert!(status.success());
    let pool = ProcMacroServerPool::with_command_and_protocol(true, protocol, move |protocol| {
        let mut command = Command::new(&server);
        command.env("RUST_ANALYZER_INTERNALS_DO_NOT_USE", "this is unstable");
        if protocol == ProtocolFormat::Bidirectional {
            command.args(super::bidirectional::BIDIRECTIONAL_FORMAT_ARGS);
        }
        command
    });
    Some((pool, lib, dir))
}

#[test]
fn expands_with_the_proc_macro_server_of_the_toolchain() {
    let Some((pool, lib, _dir)) = real_proc_macro_server() else {
        return;
    };
    let version = pool.request_expander_version().unwrap();
    assert!(
        version >= ProMacroExpanderVersion::EncodeCloseSpanVersion,
        "{version:?}"
    );
    let expander = expander(pool, Duration::from_secs(60));
    let def = |name: &str| RsProcMacroData {
        name: name.into(),
        artifact: ProcMacroArtifact {
            path: lib.clone(),
            hash: HashCode::compute("test_proc_macros"),
        },
    };
    let expand_text =
        |name: &str, item: &str, attr: Option<&MappedText>, env: &IndexMap<String, String>| {
            let ranges = RangeMap::from_range(MappedTextRange::new(0, 0, item.len() as u32));
            expander
                .expand_lowered_macro_as_text_with_err(
                    &def(name),
                    create_rust_psi_builder(item),
                    &ranges,
                    attr,
                    env,
                )
                .unwrap()
        };
    let to_call_body = |ranges: &RangeMap, text: &str, token: &str| {
        let offset = text
            .find(token)
            .unwrap_or_else(|| panic!("no {token} in {text}"));
        ranges.map_offset_from_expansion_to_call_body(offset as u32, StickTo::Right)
    };

    let item = "struct Config { port: u16 }";
    let no_env = IndexMap::new();
    let (text, ranges) = expand_text("Describe", item, None, &no_env);
    assert_eq!(
        text.split_whitespace().collect::<String>(),
        "implDescribeforConfig{fndescribe()->&'staticstr{\"described\"}}"
    );
    assert_eq!(to_call_body(&ranges, &text, "Config"), Some(7));
    assert_eq!(to_call_body(&ranges, &text, "impl"), None);
    assert_eq!(to_call_body(&ranges, &text, "described"), None);

    let item = "async fn main() { let x = 1; }";
    let attr = MappedText::single("tokio::main".to_owned(), 100);
    let (text, ranges) = expand_text("main", item, Some(&attr), &no_env);
    assert_eq!(
        text.split_whitespace().collect::<String>(),
        "fnmain(){block_on(async{letx=1;})}"
    );
    assert_eq!(to_call_body(&ranges, &text, "fn"), Some(6));
    assert_eq!(to_call_body(&ranges, &text, "main"), Some(9));
    assert_eq!(to_call_body(&ranges, &text, "let"), Some(18));
    assert_eq!(to_call_body(&ranges, &text, "1"), Some(26));
    assert_eq!(to_call_body(&ranges, &text, "block_on"), None);

    let env = IndexMap::from([
        ("BUILD_SCRIPT_VAR".to_owned(), "from build.rs".to_owned()),
        (
            "OUT_DIR".to_owned(),
            "/target/debug/build/foo/out".to_owned(),
        ),
    ]);
    let (text, _) = expand_text("build_info", "x", None, &env);
    assert_eq!(
        text.trim_end(),
        "\"/target/debug/build/foo/out\" \"from build.rs\""
    );
}

fn proc_macro_def(lib: &std::path::Path, name: &str) -> RsProcMacroData {
    RsProcMacroData {
        name: name.into(),
        artifact: ProcMacroArtifact {
            path: lib.to_path_buf(),
            hash: HashCode::compute("test_proc_macros"),
        },
    }
}

fn expand_text_with(
    expander: &ProcMacroExpander,
    def: &RsProcMacroData,
    body: &str,
    attr: Option<&MappedText>,
) -> String {
    let ranges = RangeMap::from_range(MappedTextRange::new(0, 0, body.len() as u32));
    expander
        .expand_lowered_macro_as_text_with_err(
            def,
            create_rust_psi_builder(body),
            &ranges,
            attr,
            &IndexMap::new(),
        )
        .unwrap()
        .0
}

#[test]
fn span_location_with_the_bidirectional_protocol() {
    let Some((pool, lib, dir)) = real_proc_macro_server_with(ProtocolFormat::Bidirectional) else {
        return;
    };
    let version = pool.request_expander_version().unwrap();
    assert!(
        version >= ProMacroExpanderVersion::RustAnalyzerSpanSupport,
        "{version:?}"
    );
    assert_eq!(pool.protocol(), ProtocolFormat::Bidirectional);
    let expander = expander(pool, Duration::from_secs(60));
    let def = proc_macro_def(&lib, "location");

    let path = camino::Utf8PathBuf::from_path_buf(dir.path().join("main.rs")).unwrap();
    let text = "fn main() {\n    let x = location!(answer + 1);\n}\n";
    let body_offset = text.find("answer").unwrap() as u32;
    let call_site = Arc::new(ProcMacroCallSite {
        path: path.clone(),
        text: Arc::from(text),
        body_offset,
    });
    let (expansion, dependencies) = record_dependencies(Some(call_site.clone()), || {
        expand_text_with(&expander, &def, "answer + 1", None)
    });
    assert_eq!(
        expansion.trim(),
        format!("\"Some(\\\"{path}\\\") 2:23 Some(\\\"answer\\\")\"")
    );
    // The expansion depends on the location of the call
    assert!(dependencies.is_up_to_date(Some(&call_site)));
    let moved = ProcMacroCallSite {
        body_offset: body_offset + 1,
        ..(*call_site).clone()
    };
    assert!(!dependencies.is_up_to_date(Some(&moved)));

    // Without a known location, spans are in no file
    let expansion = expand_text_with(&expander, &def, "answer + 1", None);
    assert_eq!(expansion.trim(), "\"None 1:1 None\"");
}

#[test]
fn bidirectional_protocol_falls_back_to_json() {
    let Some((pool, _lib, _dir)) = real_proc_macro_server() else {
        return;
    };
    drop(pool);
    // A server that does not understand `--format` exits
    let pool = ProcMacroServerPool::with_command_and_protocol(
        true,
        ProtocolFormat::Bidirectional,
        |protocol| {
            let mut command = Command::new("sh");
            let script = match protocol {
                ProtocolFormat::Bidirectional => "exit 2",
                ProtocolFormat::JsonLegacy => {
                    "while IFS= read -r line; do printf '{\"ApiVersionCheck\":3}\\n'; done"
                }
            };
            command.arg("-c").arg(script);
            command
        },
    );
    assert_eq!(
        pool.request_expander_version().unwrap(),
        ProMacroExpanderVersion::HasGlobalSpans
    );
    assert_eq!(pool.protocol(), ProtocolFormat::JsonLegacy);
}

#[test]
fn stateful_attribute_macro_sees_all_invocations() {
    for protocol in [ProtocolFormat::JsonLegacy, ProtocolFormat::Bidirectional] {
        let Some((pool, lib, _dir)) = real_proc_macro_server_with(protocol) else {
            return;
        };
        let expander = Arc::new(expander(pool, Duration::from_secs(60)));
        let register = proc_macro_def(&lib, "register");
        thread::scope(|scope| {
            for index in 0..8 {
                let expander = expander.clone();
                let register = register.clone();
                scope.spawn(move || {
                    let attr = MappedText::single(format!("item{index}"), 100);
                    expand_text_with(&expander, &register, "struct S;", Some(&attr));
                });
            }
        });
        let registered =
            expand_text_with(&expander, &proc_macro_def(&lib, "registered"), "x", None);
        let registered = registered.trim().trim_matches('"');
        let mut names: Vec<&str> = registered.split(',').collect();
        names.sort();
        assert_eq!(
            names,
            (0..8).map(|it| format!("item{it}")).collect::<Vec<_>>(),
            "{protocol:?}"
        );
    }
}

#[test]
fn expansions_depend_on_build_script_inputs() {
    let (pool, _state) = server_with(true, &[]);
    let expander = expander(pool, Duration::from_secs(10));
    let package = tempfile::tempdir().unwrap();
    let root = camino::Utf8Path::from_path(package.path()).unwrap();
    let out_dir = root.join("target/debug/build/foo-1/out");
    std::fs::create_dir_all(&out_dir).unwrap();
    std::fs::write(
        out_dir.parent().unwrap().join("output"),
        "cargo:rerun-if-changed=proto/api.proto\ncargo:rerun-if-changed=build.rs\n",
    )
    .unwrap();
    std::fs::create_dir_all(root.join("proto")).unwrap();
    let proto = root.join("proto/api.proto");
    std::fs::write(&proto, "message A {}").unwrap();
    let env = IndexMap::from([
        ("CARGO_MANIFEST_DIR".to_owned(), root.to_string()),
        ("OUT_DIR".to_owned(), out_dir.to_string()),
    ]);

    let (expansion, dependencies) = record_dependencies(None, || {
        expander.expand_macro_as_tt_with_err(&body("a"), None, "identity", "/lib.so", &env)
    });
    assert_eq!(expansion, Ok(body("a")));
    assert_eq!(dependencies.files().collect::<Vec<_>>(), [proto.as_path()]);
    assert!(dependencies.is_up_to_date(None));
    std::fs::write(&proto, "message A { int32 b = 1; }").unwrap();
    assert!(!dependencies.is_up_to_date(None));
}
