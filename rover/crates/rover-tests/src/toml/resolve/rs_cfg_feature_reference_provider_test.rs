//! Ported from intellij-rust: src/test/kotlin/org/rust/toml/resolve/RsCfgFeatureReferenceProviderTest.kt

use rover_test_harness::harness::RsResolveTestBase;
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported};
use rover_test_harness::kotlin_dsl::file_tree_from_kotlin;

/// `doResolveTest { ... }`: `resolveByFileTree<RsLitExpr>` of the built file tree.
fn do_resolve_test(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let tree = file_tree_from_kotlin(ctx.call.code(0)?)?;
    RsResolveTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .resolve_by_tree(&tree);
    Ok(())
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register_non_literal(
        "RsCfgFeatureReferenceProviderTest",
        "doResolveTest",
        do_resolve_test,
    );
}
