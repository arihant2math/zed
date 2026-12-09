//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/completion/RsDeriveCompletionProviderTest.kt

use rover_core::resolve::known_items::KnownDerivableTrait;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::register_ported;

fn test_complete_with_dependencies(ctx: &MethodContext<'_>) {
    let traits = KnownDerivableTrait::VALUES
        .into_iter()
        .filter(|it| it.is_std() && !it.dependencies().is_empty());
    for derivable in traits {
        let variant = derivable
            .with_dependencies()
            .iter()
            .map(|it| it.name())
            .collect::<Vec<_>>()
            .join(", ");
        let name = derivable.name();
        let code = format!(
            "
                    #[derive({}/*caret*/)]
                    struct Foo;
                ",
            &name[..name.len() - 1]
        );
        ctx.call_str("checkContainsCompletion", &[&variant, &code]);
    }
}

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(
        runner,
        "RsDeriveCompletionProviderTest",
        [test_complete_with_dependencies]
    );
}
