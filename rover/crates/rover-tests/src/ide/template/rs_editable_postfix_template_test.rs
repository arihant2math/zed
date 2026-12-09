//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/template/postfix/editable/RsEditablePostfixTemplateTest.kt

use rover_ide::template::postfix::AssertPostfixTemplate;
use rover_ide::template::postfix::editable::{
    PostfixTemplateExpressionCondition, RsPostfixTemplateExpressionCondition, Type,
};
use rover_ide::template::postfix::rs_postfix_template_provider::PostfixTemplate;
use rover_test_harness::fixture::TestFixture;
use rover_test_harness::harness::check_by_text;
use rover_test_harness::hooks::{PostfixTemplateData, expect_hook};
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, MethodContext, Unsupported};
use rover_test_harness::register_ported;
use rover_test_harness::util::single_project;
use rover_test_harness::util::trim_indent;
use rustc_hash::FxHashSet;

pub fn register(runner: &mut CorpusRunner) {
    runner.register("RsEditablePostfixTemplateTest", "doTest", do_test);
    register_ported!(
        runner,
        "RsEditablePostfixTemplateTest",
        [
            test_template_id_after_reload,
            test_template_key_after_reload,
            test_attribute_topmost_after_reload,
            test_changed_builtin_template,
            test_type_conditions_after_reload,
            test_user_entered_type_name_condition_after_reload,
            test_reload_several_type_conditions_at_once,
            test_template_without_selected_type_will_work_with_any_type,
            test_template_with_one_specific_type_is_not_applicable_to_other_types,
            test_template_applicable_to_user_entered_type,
            test_template_user_entered_type_with_full_path,
        ]
    );
}

type Condition = RsPostfixTemplateExpressionCondition;

/// `RsEditablePostfixTemplate(templateId, templateName, templateText, "", conditions,
/// useTopmostExpression, myProvider)`.
fn editable_template(
    template_id: &str,
    template_name: &str,
    template_text: &str,
    conditions: Vec<Condition>,
    use_topmost_expression: bool,
) -> PostfixTemplateData {
    PostfixTemplateData {
        id: template_id.to_owned(),
        key: format!(".{template_name}"),
        template_text: template_text.to_owned(),
        example: String::new(),
        conditions,
        use_topmost_expression,
        builtin_template_id: None,
        is_builtin: false,
    }
}

fn template_with_condition(condition: Condition) -> PostfixTemplateData {
    editable_template("myId", "myKey", "", vec![condition], true)
}

/// `TemplateCondition(type)` for every type but `UserEntered`.
fn type_conditions() -> Vec<Condition> {
    Type::ALL
        .into_iter()
        .filter(|it| *it != Type::UserEntered)
        .map(|it| Condition::new(it, ""))
        .collect()
}

#[track_caller]
fn reload_template(fixture: &TestFixture, template: &PostfixTemplateData) -> PostfixTemplateData {
    expect_hook(fixture.hooks().reload_postfix_template(template))
}

#[track_caller]
fn reload_conditions(
    fixture: &TestFixture,
    template: &PostfixTemplateData,
) -> FxHashSet<Condition> {
    reload_template(fixture, template)
        .conditions
        .into_iter()
        .collect()
}

/// `createAndRegisterTemplate(templateName, templateText, conditions)`.
#[track_caller]
fn create_and_register_template(
    fixture: &TestFixture,
    template_name: &str,
    template_text: &str,
    conditions: &[Condition],
) {
    let template = editable_template(
        "myId",
        template_name,
        template_text,
        conditions.to_vec(),
        true,
    );
    expect_hook(
        fixture
            .hooks()
            .set_custom_postfix_templates(fixture.db(), &[template]),
    );
}

/// `doTest(before, after, templateName, templateText)`: expands the template registered with
/// `templateName` and `templateText` by typing a tab.
fn do_test(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    if call.positional().len() > 4 || call.named("conditions").is_some() {
        return Err(Unsupported::new("`doTest` with conditions"));
    }
    let before = trim_indent(call.string(0)?);
    let after = trim_indent(call.string(1)?);
    let (template_name, template_text) = (call.string(2)?, call.string(3)?);
    ctx.base().run(|fixture| {
        create_and_register_template(fixture, template_name, template_text, &[]);
        check_by_text(fixture, &before, &after, "main.rs", |fixture| {
            let hooks = fixture.hooks().clone();
            fixture.with_editor(|db, editor| expect_hook(hooks.type_text(db, editor, "\t")));
        });
    });
    Ok(())
}

/// `checkApplicability(isApplicable, templateName, testCase, conditions)`.
#[track_caller]
fn check_applicability(
    fixture: &mut TestFixture,
    is_applicable: bool,
    template_name: &str,
    test_case: &str,
    conditions: &[Condition],
) {
    fixture.inline_main(test_case);
    assert!(
        test_case.contains("/*caret*/") || test_case.contains("<caret>"),
        "Please, add `/*caret*/` or `<caret>` marker to\n{test_case}"
    );
    create_and_register_template(fixture, template_name, "", conditions);
    let result = expect_hook(fixture.hooks().is_custom_postfix_template_applicable(
        fixture.db(),
        fixture.editor(),
        &format!(".{template_name}"),
    ));
    let types = conditions
        .iter()
        .map(PostfixTemplateExpressionCondition::presentable_name)
        .collect::<Vec<_>>()
        .join(", ");
    assert!(
        result == is_applicable,
        "custom postfix template {} {} be applicable to given case:\n{test_case}",
        if types.is_empty() {
            String::new()
        } else {
            format!("with types: '{types}' ")
        },
        if is_applicable { "should" } else { "shouldn't" },
    );
}

fn test_template_id_after_reload(ctx: &MethodContext<'_>) {
    ctx.run(|fixture| {
        let template = editable_template("myId", "myKey", "", Vec::new(), true);
        assert_eq!("myId", reload_template(fixture, &template).id);
    });
}

fn test_template_key_after_reload(ctx: &MethodContext<'_>) {
    ctx.run(|fixture| {
        let template = editable_template("myId", "myKey", "", Vec::new(), true);
        assert_eq!(".myKey", reload_template(fixture, &template).key);
    });
}

fn test_attribute_topmost_after_reload(ctx: &MethodContext<'_>) {
    ctx.run(|fixture| {
        let template = editable_template("myId", "myKey", "", Vec::new(), true);
        assert!(reload_template(fixture, &template).use_topmost_expression);
        let template = editable_template("myId", "myKey", "", Vec::new(), false);
        assert!(!reload_template(fixture, &template).use_topmost_expression);
    });
}

fn test_changed_builtin_template(ctx: &MethodContext<'_>) {
    ctx.run(|fixture| {
        let builtin_template_id = AssertPostfixTemplate::new().id();
        let template = PostfixTemplateData {
            builtin_template_id: Some(builtin_template_id.clone()),
            is_builtin: true,
            ..editable_template("myId", "myKey", "", Vec::new(), true)
        };
        let reloaded = reload_template(fixture, &template);
        assert!(
            reloaded.builtin_template_id.is_some(),
            "{reloaded:?} is not a `PostfixChangedBuiltinTemplate`"
        );
        assert_eq!("myId", reloaded.id);
        assert_eq!(Some(builtin_template_id), reloaded.builtin_template_id);
        assert!(reloaded.is_builtin);
    });
}

fn test_type_conditions_after_reload(ctx: &MethodContext<'_>) {
    ctx.run(|fixture| {
        for condition in type_conditions() {
            assert_eq!(
                reload_conditions(fixture, &template_with_condition(condition.clone())),
                FxHashSet::from_iter([condition])
            );
        }
    });
}

fn test_user_entered_type_name_condition_after_reload(ctx: &MethodContext<'_>) {
    ctx.run(|fixture| {
        let condition = Condition::new(Type::UserEntered, "Test::TypeName");
        assert_eq!(
            reload_conditions(fixture, &template_with_condition(condition.clone())),
            FxHashSet::from_iter([condition])
        );
    });
}

fn test_reload_several_type_conditions_at_once(ctx: &MethodContext<'_>) {
    ctx.run(|fixture| {
        let conditions = type_conditions();
        let template = editable_template("myId", "myKey", "", conditions.clone(), true);
        assert_eq!(
            reload_conditions(fixture, &template),
            conditions.into_iter().collect::<FxHashSet<_>>()
        );
    });
}

fn test_template_without_selected_type_will_work_with_any_type(ctx: &MethodContext<'_>) {
    let values = [
        "true",
        "123",
        "\"test string\"",
        "(1,2,3)",
        "()",
        "struct S; S{}",
        "[1,2,3]",
        "let s: &[i32] = &[1,2,3][..]; s",
    ];
    ctx.run(|fixture| {
        for value in values {
            check_applicability(
                fixture,
                true,
                "key",
                &format!(
                    "
                fn main() {{
                    let i = {{{value}}};
                    i.key<caret>
                }}
            "
                ),
                &[],
            );
        }
    });
}

fn test_template_with_one_specific_type_is_not_applicable_to_other_types(ctx: &MethodContext<'_>) {
    let values_and_types = [
        ("true", Type::Bool),
        ("123", Type::Number),
        ("(1,2,3)", Type::Tuple),
        ("()", Type::Unit),
        ("struct S; S{}", Type::Adt),
        ("[1,2,3]", Type::Array),
        ("let s: &[i32] = &[1,2,3][..]; s", Type::Slice),
    ];
    ctx.run(|fixture| {
        for a in values_and_types {
            for b in values_and_types {
                check_applicability(
                    fixture,
                    a == b,
                    "key",
                    &format!(
                        "
                    fn main() {{
                        let i = {{{}}};
                        i.key<caret>
                    }}
                ",
                        b.0
                    ),
                    &[Condition::new(a.1, "")],
                );
            }
        }
    });
}

fn test_template_applicable_to_user_entered_type(ctx: &MethodContext<'_>) {
    let condition = Condition::new(Type::UserEntered, "MyEnum");
    ctx.run(|fixture| {
        check_applicability(
            fixture,
            true,
            "key",
            r#"
                enum MyEnum { A, B, C }
                fn main() {
                    let e = MyEnum::A;
                    e.key<caret>
                }
            "#,
            std::slice::from_ref(&condition),
        );
        check_applicability(
            fixture,
            false,
            "key",
            r#"
                enum MyEnum2 { A, B, C }
                fn main() {
                    let e = MyEnum2::A;
                    e.key<caret>
                }
            "#,
            std::slice::from_ref(&condition),
        );
    });
}

fn test_template_user_entered_type_with_full_path(ctx: &MethodContext<'_>) {
    ctx.run(|fixture| {
        let project_name = single_project(&***fixture.cargo_projects())
            .presentable_name()
            .to_owned();
        let condition =
            Condition::new(Type::UserEntered, &format!("{project_name}::myMod::MyEnum"));
        check_applicability(
            fixture,
            true,
            "key",
            r#"
                mod myMod { enum MyEnum { A, B, C } }
                enum MyEnum { C, B, A }

                fn main() {
                    let e = myMod::MyEnum::A;
                    e.key<caret>
                }
            "#,
            std::slice::from_ref(&condition),
        );
        check_applicability(
            fixture,
            false,
            "key",
            r#"
                mod myMod { enum MyEnum { A, B, C } }
                enum MyEnum { C, B, A }

                fn main() {
                    let e = MyEnum::A;
                    e.key<caret>
                }
            "#,
            std::slice::from_ref(&condition),
        );
    });
}
