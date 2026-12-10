//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/formatter/RsFormatterTest.kt

use std::sync::Arc;

use rover_ide::formatter::CodeStyleSettings;
use rover_ide::formatter::settings::RsCodeStyleSettings;
use rover_ide::framework::CommonCodeStyleSettings;
use rover_test_harness::fixture::RsTestBase;
use rover_test_harness::golden::{GoldenDir, dirs};
use rover_test_harness::hooks::expect_hook;
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, MethodContext, Unsupported};
use rover_test_harness::register_ported;
use rover_test_harness::util::trim_indent;

/// `doTextTest(before, after)` of `RsFormatterTestBase` with the code style `common` and the
/// Rust code style `custom`.
fn do_text_test(
    base: RsTestBase,
    common: CommonCodeStyleSettings,
    custom: RsCodeStyleSettings,
    before: &str,
    after: &str,
) {
    base.run(|fixture| {
        fixture
            .db()
            .register_service(Arc::new(CodeStyleSettings::new(common.clone(), custom)));
        fixture.inline_main(&trim_indent(before));
        let hooks = fixture.hooks().clone();
        fixture.with_editor(|db, editor| expect_hook(hooks.reformat(db, editor, None)));
        fixture.check_result(&trim_indent(after));
    });
}

/// The flag of a `common()::OPTION` or `custom()::OPTION` property reference.
fn code_style_option<'a>(
    common: &'a mut CommonCodeStyleSettings,
    custom: &'a mut RsCodeStyleSettings,
    property: &str,
) -> Result<&'a mut bool, Unsupported> {
    let unknown = || Unsupported::new(format!("unknown code style option `{property}`"));
    if let Some(name) = property.strip_prefix("common()::") {
        return Ok(match name {
            "ALIGN_MULTILINE_PARAMETERS" => &mut common.align_multiline_parameters,
            "ALIGN_MULTILINE_PARAMETERS_IN_CALLS" => {
                &mut common.align_multiline_parameters_in_calls
            }
            "ALIGN_MULTILINE_CHAINED_METHODS" => &mut common.align_multiline_chained_methods,
            _ => return Err(unknown()),
        });
    }
    let name = property.strip_prefix("custom()::").ok_or_else(|| {
        Unsupported::new(format!(
            "the code style option `{property}` is not supported"
        ))
    })?;
    Ok(match name {
        "ALIGN_RET_TYPE" => &mut custom.align_ret_type,
        "ALIGN_WHERE_CLAUSE" => &mut custom.align_where_clause,
        "ALIGN_TYPE_PARAMS" => &mut custom.align_type_params,
        "ALIGN_WHERE_BOUNDS" => &mut custom.align_where_bounds,
        "INDENT_WHERE_CLAUSE" => &mut custom.indent_where_clause,
        "ALLOW_ONE_LINE_MATCH" => &mut custom.allow_one_line_match,
        "PRESERVE_PUNCTUATION" => &mut custom.preserve_punctuation,
        "SPACE_AROUND_ASSOC_TYPE_BINDING" => &mut custom.space_around_assoc_type_binding,
        _ => return Err(unknown()),
    })
}

/// `doTextTest(optionProperty, before, afterOn = before, afterOff = before)`: formats with the
/// option on, then off.
fn do_text_test_with_option(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let property = call.code(0)?;
    let before = call.string(1)?;
    let after_on = call
        .named("afterOn")
        .and_then(|it| it.as_str())
        .or_else(|| call.optional_string(2))
        .unwrap_or(before);
    let after_off = call
        .named("afterOff")
        .and_then(|it| it.as_str())
        .or_else(|| call.optional_string(3))
        .unwrap_or(before);
    let mut common = CommonCodeStyleSettings::default();
    let mut custom = RsCodeStyleSettings::default();
    *code_style_option(&mut common, &mut custom, property)? = true;
    do_text_test(ctx.base(), common.clone(), custom, before, after_on);
    *code_style_option(&mut common, &mut custom, property)? = false;
    do_text_test(ctx.base(), common, custom, before, after_off);
    Ok(())
}

fn test_min_number_of_blank_lines(ctx: &MethodContext<'_>) {
    let settings = RsCodeStyleSettings {
        min_number_of_blanks_between_items: 2,
        ..RsCodeStyleSettings::default()
    };
    let case = GoldenDir::new(dirs::FORMATTER).case(&ctx.method.name);
    let before = case.load("rs");
    let after = GoldenDir::at(case.path("rs").parent().expect("a fixture directory"))
        .case(&format!("{}_after", case.name()))
        .load("rs");
    do_text_test(
        ctx.base(),
        CommonCodeStyleSettings::default(),
        settings,
        &before,
        &after,
    );
}

fn test_preserve_punctuation_settings(ctx: &MethodContext<'_>) {
    let settings = RsCodeStyleSettings {
        preserve_punctuation: true,
        ..RsCodeStyleSettings::default()
    };
    let code = "
            use foo::{bar};

            fn main() {
                let _ = S { foo: 1, bar: 2, };
                match x {
                    1 => 1,
                    2 => { 2 },
                    3 => { 3 }
                    4 => loop {},
                    5 => 5,
                    6 => if true {} else {},
                    7 => 7
                }
                return
            }
        ";
    do_text_test(
        ctx.base(),
        CommonCodeStyleSettings::default(),
        settings,
        code,
        code,
    );
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register_non_literal("RsFormatterTest", "doTextTest", do_text_test_with_option);
    register_ported!(
        runner,
        "RsFormatterTest",
        [
            test_min_number_of_blank_lines,
            test_preserve_punctuation_settings
        ]
    );
}
