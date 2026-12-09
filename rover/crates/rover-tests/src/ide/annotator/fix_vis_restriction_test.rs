//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/annotator/fixes/FixVisRestrictionTest.kt

use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::register_ported;

fn test_do_not_annotate_short_version_of_visibility_restriction(ctx: &MethodContext<'_>) {
    for restriction in ["crate", "self", "super"] {
        let code = format!(
            "
                mod foo {{
                    pub({restriction}/*caret*/) fn bar() {{}}
                }}
            "
        );
        ctx.call_str(
            "checkFixIsUnavailable",
            &["Fix visibility restriction", &code],
        );
    }
}

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(
        runner,
        "FixVisRestrictionTest",
        [test_do_not_annotate_short_version_of_visibility_restriction]
    );
}
