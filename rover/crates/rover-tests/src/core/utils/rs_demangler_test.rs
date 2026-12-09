//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/utils/RsDemanglerTest.kt

use rover_core::utils::RsDemangler;
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, MethodContext, Unsupported};
use rover_test_harness::register_ported;

fn check(symbol: &str, expected: &str, skip_hash: bool) {
    let actual = RsDemangler::demangle(symbol);
    assert!(actual.is_valid, "error demangling");
    assert_eq!(expected, actual.format(skip_hash));
}

fn check_error(symbol: &str) {
    let result = RsDemangler::demangle(symbol);
    assert!(!result.is_valid, "succeeded in demangling");
    assert_eq!(symbol, result.format(false));
}

/// `check(symbol, expected, skipHash)` and `checkError(symbol)`.
fn demangler_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    match call.callee.as_str() {
        "check" => check(
            call.string(0)?,
            call.string(1)?,
            call.named_bool("skipHash").unwrap_or(false),
        ),
        _ => check_error(call.string(0)?),
    }
    Ok(())
}

fn test_don_t_panic(_: &MethodContext<'_>) {
    for symbol in [
        "_ZN2222222222222222222222EE",
        "_ZN5*70527e27.ll34csaғE",
        "_ZN5*70527a54.ll34_$b.1E",
        r"
            _ZN5~saäb4e
            2734cOsbE
            5usage20h)3\0\0\0\0\0\0\07e2734cOsbE
        ",
    ] {
        RsDemangler::demangle(symbol).format(false);
    }
}

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(runner, "RsDemanglerTest", [test_don_t_panic]);
    runner.register("RsDemanglerTest", "check", demangler_driver);
    runner.register("RsDemanglerTest", "checkError", demangler_driver);
}
