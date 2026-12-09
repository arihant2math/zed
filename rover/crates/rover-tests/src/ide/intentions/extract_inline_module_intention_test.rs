//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/intentions/ExtractInlineModuleIntentionTest.kt

use rover_test_harness::file_tree::file_tree;
use rover_test_harness::harness::RsIntentionTestBase;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::register_ported;

fn do_test(
    ctx: &MethodContext<'_>,
    before: impl FnOnce(&mut rover_test_harness::file_tree::FileTreeBuilder),
    after: impl FnOnce(&mut rover_test_harness::file_tree::FileTreeBuilder),
) {
    RsIntentionTestBase::new("ExtractInlineModuleIntention")
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .do_test_with_trees(&file_tree(before), &file_tree(after));
}

fn test_valid_extract_inline_module(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        |b| {
            b.rust(
                "main.rs",
                r#"
                mod /*caret*/foo {
                    // function
                    fn a() {}
                }

                fn main() {}
            "#,
            );
        },
        |b| {
            b.rust(
                "main.rs",
                r#"
                mod foo;

                fn main() {}
            "#,
            );
            b.rust(
                "foo.rs",
                r#"
                // function
                fn a() {}
            "#,
            );
        },
    );
}

fn test_extract_non_root_module(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        |b| {
            b.rust(
                "main.rs",
                r#"
                mod foo;

                fn main() {}
            "#,
            );
            b.rust(
                "foo.rs",
                r#"
                mod /*caret*/bar {
                    fn baz() {}
                }
            "#,
            );
        },
        |b| {
            b.rust(
                "main.rs",
                r#"
                mod foo;

                fn main() {}
            "#,
            );
            b.rust(
                "foo.rs",
                r#"
                mod bar;
            "#,
            );
            b.dir("foo", |b| {
                b.rust(
                    "bar.rs",
                    r#"
                    fn baz() {}
                "#,
                );
            });
        },
    );
}

fn test_keep_existing_file_content(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        |b| {
            b.rust(
                "main.rs",
                r#"
                mod /*caret*/foo {
                    fn b() {}
                }

                fn main() {}
            "#,
            );
            b.rust(
                "foo.rs",
                r#"
                fn a() {}
            "#,
            );
        },
        |b| {
            b.rust(
                "main.rs",
                r#"
                mod foo;

                fn main() {}
            "#,
            );
            b.rust(
                "foo.rs",
                r#"
                fn a() {}

                fn b() {}
            "#,
            );
        },
    );
}

fn test_extracting_module_preserves_attributes_and_visibility(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        |b| {
            b.rust(
                "main.rs",
                r#"
                #[cfg(test)]
                pub(in super) mod /*caret*/tests {
                    #[test]
                    fn foo() {}
                }
            "#,
            );
        },
        |b| {
            b.rust(
                "main.rs",
                r#"
                #[cfg(test)]
                pub(in super) mod tests;
            "#,
            );
            b.rust(
                "tests.rs",
                r#"
                #[test]
                fn foo() {}
            "#,
            );
        },
    );
}

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(
        runner,
        "ExtractInlineModuleIntentionTest",
        [
            test_valid_extract_inline_module,
            test_extract_non_root_module,
            test_keep_existing_file_content,
            test_extracting_module_preserves_attributes_and_visibility
        ]
    );
}
