//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/annotator/fixes/AddUnsafeFixTest.kt

use rover_test_harness::harness::HighlightFlags;
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported, annotation_base};

/// `checkNoAddUnsafeFixOnMainFun(filePath)`: "Add unsafe to function" is not offered for a call
/// in the `main` function of the file `filePath`.
fn check_no_add_unsafe_fix_on_main_fun(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let file_path = ctx.call.string(0)?;
    let text = format!(
        r#"
    //- {file_path}
        unsafe fn foo() {{}}

        fn main() {{
            <error descr="Call to unsafe function requires unsafe function or block [E0133]">foo()/*caret*/</error>;
        }}
    "#
    );
    annotation_base(ctx).check_fix_is_unavailable_by_file_tree(
        "Add unsafe to function",
        &text,
        HighlightFlags::default(),
        true,
    );
    Ok(())
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register(
        "AddUnsafeFixTest",
        "checkNoAddUnsafeFixOnMainFun",
        check_no_add_unsafe_fix_on_main_fun,
    );
}
