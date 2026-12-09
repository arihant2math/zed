//! Ported from intellij-rust: src/test/kotlin/org/rust/toml/completion/CargoTomlDependencyKeysCompletionProviderTest.kt
//! Ported from intellij-rust: src/test/kotlin/org/rust/toml/completion/LocalCargoTomlCompletionTestBase.kt

use std::sync::Arc;

use indexmap::IndexMap;
use rover_base::experiments::RsExperiments;
use rover_test_harness::harness::CargoTomlTestBase;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::register_ported;
use rover_toml::crates::local::crates_local_index_service::{
    CargoRegistryCrate, CratesLocalIndexService,
};
use rover_toml::crates::local::test_crates_local_index_service_impl::TestCratesLocalIndexServiceImpl;

/// The parameters of the test class: a key prefix, the key and the delimiters of its value.
const KEYS: [(&str, &str, &str, &str); 10] = [
    ("b", "branch", "\"", "\""),
    ("d", "default-features", "", ""),
    ("f", "features", "[", "]"),
    ("g", "git", "\"", "\""),
    ("o", "optional", "", ""),
    ("pac", "package", "\"", "\""),
    ("pat", "path", "\"", "\""),
    ("reg", "registry", "\"", "\""),
    ("rev", "rev", "\"", "\""),
    ("t", "tag", "\"", "\""),
];

/// `LocalCargoTomlCompletionTestBase`: the crates local index is enabled and mocked with the
/// crate `foo` of version `0.1.0` (`withMockedCrates`).
fn local_base(ctx: &MethodContext<'_>) -> CargoTomlTestBase {
    let mut config = ctx.config.clone();
    config
        .experimental_features
        .push((RsExperiments::CRATES_LOCAL_INDEX.into(), true));
    config.set_up.push(Arc::new(|fixture| {
        let index = TestCratesLocalIndexServiceImpl::new();
        let mut crates = IndexMap::new();
        crates.insert("foo".to_owned(), CargoRegistryCrate::of(&["0.1.0"]));
        index.set_test_crates(crates);
        fixture
            .db()
            .register_service::<dyn CratesLocalIndexService>(Arc::new(index));
    }));
    CargoTomlTestBase::new()
        .with_config(config)
        .named(&ctx.method.name)
}

fn expand(
    template: &str,
    (prefix, key_name, value_start, value_end): (&str, &str, &str, &str),
) -> String {
    template
        .replace("${prefix}", prefix)
        .replace("$keyName", key_name)
        .replace("$valueStart", value_start)
        .replace("$valueEnd", value_end)
}

fn do_first_completion(ctx: &MethodContext<'_>, before: &str, after: &str) {
    for key in KEYS {
        local_base(ctx).do_first_completion(&expand(before, key), &expand(after, key));
    }
}

fn check_no_completion(ctx: &MethodContext<'_>, code: &str) {
    for key in KEYS {
        local_base(ctx).check_no_completion(&expand(code, key));
    }
}

fn test_complete_inline_table(ctx: &MethodContext<'_>) {
    do_first_completion(
        ctx,
        "
        [dependencies]
        foo = { ${prefix}<caret> }
    ",
        "
        [dependencies]
        foo = { $keyName = $valueStart<caret>$valueEnd }
    ",
    );
}

fn test_complete_inline_table_when_another_key_already_exists(ctx: &MethodContext<'_>) {
    do_first_completion(
        ctx,
        "
        [dependencies]
        foo = { features = [], ${prefix}<caret> }
    ",
        "
        [dependencies]
        foo = { features = [], $keyName = $valueStart<caret>$valueEnd }
    ",
    );
}

fn test_complete_table(ctx: &MethodContext<'_>) {
    do_first_completion(
        ctx,
        "
        [dependencies.foo]
        ${prefix}<caret>
    ",
        "
        [dependencies.foo]
        $keyName = $valueStart<caret>$valueEnd
    ",
    );
}

fn test_complete_when_another_key_already_exists(ctx: &MethodContext<'_>) {
    do_first_completion(
        ctx,
        "
        [dependencies.foo]
        version = \"0.1.0\"
        ${prefix}<caret>
    ",
        "
        [dependencies.foo]
        version = \"0.1.0\"
        $keyName = $valueStart<caret>$valueEnd
    ",
    );
}

fn test_complete_when_another_key_already_exists_after(ctx: &MethodContext<'_>) {
    do_first_completion(
        ctx,
        "
        [dependencies.foo]
        ${prefix}<caret>
        version = \"0.1.0\"
    ",
        "
        [dependencies.foo]
        $keyName = $valueStart<caret>$valueEnd
        version = \"0.1.0\"
    ",
    );
}

fn test_complete_inline_table_when_value_already_exists(ctx: &MethodContext<'_>) {
    do_first_completion(
        ctx,
        "
        [dependencies]
        foo = { ${prefix}<caret> = $valueStart$valueEnd }
    ",
        "
        [dependencies]
        foo = { $keyName = $valueStart<caret>$valueEnd }
    ",
    );
}

fn test_complete_table_when_value_already_exists(ctx: &MethodContext<'_>) {
    do_first_completion(
        ctx,
        "
        [dependencies.foo]
        ${prefix}<caret> = $valueStart$valueEnd
    ",
        "
        [dependencies.foo]
        $keyName = $valueStart<caret>$valueEnd
    ",
    );
}

fn test_no_completion_in_inline_table_value(ctx: &MethodContext<'_>) {
    check_no_completion(
        ctx,
        "
        [dependencies]
        foo = { key = \"${prefix}<caret>\" }
    ",
    );
}

fn test_no_completion_in_property_value(ctx: &MethodContext<'_>) {
    check_no_completion(
        ctx,
        "
        [dependencies.foo]
        key = ${prefix}<caret>
    ",
    );
}

fn test_no_completion_for_version_in_values(ctx: &MethodContext<'_>) {
    for key in KEYS {
        let base = local_base(ctx);
        let code = expand(
            "
        [dependencies.foo]
        $keyName = \"<caret>\"
    ",
            key,
        );
        base.check_not_contains_completion(&["0.1.0"], &code);
    }
}

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(
        runner,
        "CargoTomlDependencyKeysCompletionProviderTest",
        [
            test_complete_inline_table,
            test_complete_inline_table_when_another_key_already_exists,
            test_complete_table,
            test_complete_when_another_key_already_exists,
            test_complete_when_another_key_already_exists_after,
            test_complete_inline_table_when_value_already_exists,
            test_complete_table_when_value_already_exists,
            test_no_completion_in_inline_table_value,
            test_no_completion_in_property_value,
            test_no_completion_for_version_in_values
        ]
    );
}
