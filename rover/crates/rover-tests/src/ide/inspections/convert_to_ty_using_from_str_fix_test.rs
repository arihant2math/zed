//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/inspections/typecheck/ConvertToTyUsingFromStrFixTest.kt

use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported, annotation_base};

/// `simpleTestWithStr(str, expStr = str)`: the `FromStr` conversion of `str` assigned to a
/// variable of type `Aa` gives `expStr.parse().unwrap()`.
fn simple_test_with_str(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let str = ctx.call.string(0)?;
    let exp_str = ctx.call.optional_string(1).unwrap_or(str);
    let before = format!(
        r#"
        use std::str::FromStr;

        struct Aa;
        #[derive(Debug)] struct Ee;

        impl FromStr for Aa {{ type Err = Ee; fn from_str(s: &str) -> Result<Self, Self::Err> {{Ok(Aa)}} }}

        fn main () {{
            let a: Aa = <error>{str}<caret></error>;
        }}
    "#
    );
    let after = format!(
        r#"
        use std::str::FromStr;

        struct Aa;
        #[derive(Debug)] struct Ee;

        impl FromStr for Aa {{ type Err = Ee; fn from_str(s: &str) -> Result<Self, Self::Err> {{Ok(Aa)}} }}

        fn main () {{
            let a: Aa = {exp_str}.parse().unwrap();
        }}
    "#
    );
    annotation_base(ctx).check_fix_by_text("Convert to Aa using `FromStr` trait", &before, &after);
    Ok(())
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register(
        "ConvertToTyUsingFromStrFixTest",
        "simpleTestWithStr",
        simple_test_with_str,
    );
}
