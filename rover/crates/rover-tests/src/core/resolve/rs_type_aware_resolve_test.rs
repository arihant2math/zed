//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/resolve/RsTypeAwareResolveTest.kt

use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::register_ported;

fn test_trait_impl_for_various_types(ctx: &MethodContext<'_>) {
    let types = [
        "bool",
        "char",
        "&str",
        "u32",
        "f32",
        "f64",
        "()",
        "(i32)",
        "(i16,)",
        "(u32, u16)",
        "[u8; 1]",
        "&[u16]",
        "*const u8",
        "*const i8",
        "fn(u32) -> u8",
        "!",
    ];
    for type_ in types {
        let code = r#"
            trait T { fn foo(&self) {} }

            impl T for $type {
                fn foo(&self) {}
            }      //X

            fn test(s: $type) {
                s.foo()
            }    //^
        "#
        .replace("$type", type_);
        ctx.call_str("checkByCode", &[&code]);
    }
}

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(
        runner,
        "RsTypeAwareResolveTest",
        [test_trait_impl_for_various_types]
    );
}
