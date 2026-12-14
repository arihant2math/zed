// `#[macro_use] extern crate` brings an attribute macro named `test` into the macro_use prelude, where it
// shadows the built-in `#[test]` (nushell's test harness); its helper attribute `#[deps(..)]` is consumed by
// the expansion. The built-in stays reachable by path (tokio `macros_test.rs`).
#[macro_use]
extern crate rover_qa_q4_attr;

#[test]
#[deps(SOME_BINARY)] // Unresolved reference: `deps`
fn uses_custom_test() {}

#[std::prelude::v1::test] // Unresolved reference: `test`
fn builtin_by_path() {}
