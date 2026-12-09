//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/doc/RsDocRemoveDecorationTest.kt

use rover_syntax::doc_syntax::RsDocKind;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::register_ported;
use rover_test_harness::util::trim_margin;

fn data() -> Vec<(RsDocKind, String, String)> {
    vec![
        (RsDocKind::InnerEol, "//! foo".to_owned(), "foo".to_owned()),
        (RsDocKind::OuterEol, "/// foo".to_owned(), "foo".to_owned()),
        (
            RsDocKind::OuterEol,
            r#"/// foo
                   /// bar"#
                .to_owned(),
            "foo\nbar".to_owned(),
        ),
        (
            RsDocKind::OuterEol,
            r#"///   foo
                   ///   bar"#
                .to_owned(),
            "foo\nbar".to_owned(),
        ),
        (
            RsDocKind::OuterEol,
            r#"///   foo
                   /// bar"#
                .to_owned(),
            "  foo\nbar".to_owned(),
        ),
        (
            RsDocKind::OuterEol,
            r#"/// foo
                   /// ```
                   /// code {
                   ///     bar
                   /// }
                   /// ```"#
                .to_owned(),
            trim_margin(
                r#"foo
                  |```
                  |code {
                  |    bar
                  |}
                  |```"#,
            ),
        ),
        (
            RsDocKind::OuterEol,
            r#"///   foo
                   ///   ```
                   ///   code {
                   ///       bar
                   ///   }
                   ///   ```"#
                .to_owned(),
            trim_margin(
                r#"foo
                  |```
                  |code {
                  |    bar
                  |}
                  |```"#,
            ),
        ),
        (
            RsDocKind::OuterBlock,
            r#"/**
                    *  foo
                    *  bar
                    */"#
            .to_owned(),
            "foo\nbar".to_owned(),
        ),
        (
            RsDocKind::OuterBlock,
            trim_margin(
                r#"/** foo
                  | *  bar
                  | */"#,
            ),
            "foo\n*  bar".to_owned(),
        ),
        (
            RsDocKind::InnerBlock,
            r#"/*!
                    *  foo
                    *  bar
                    */"#
            .to_owned(),
            "foo\nbar".to_owned(),
        ),
        (
            RsDocKind::InnerBlock,
            trim_margin(
                r#"/*! foo
                  | *  bar
                  | */"#,
            ),
            "foo\n*  bar".to_owned(),
        ),
        (
            RsDocKind::OuterBlock,
            r#"/**
                    *  foo
                    *  ```
                    *  code {
                    *      bar
                    *  }
                    *  ```
                    */"#
            .to_owned(),
            trim_margin(
                r#"foo
                  |```
                  |code {
                  |    bar
                  |}
                  |```"#,
            ),
        ),
        (
            RsDocKind::OuterBlock,
            trim_margin(
                r#"/** foo
                  | *  ```
                  | *  code {
                  | *      bar
                  | *  }
                  | *  ```
                  | */"#,
            ),
            trim_margin(
                r#"foo
                  |*  ```
                  |*  code {
                  |*      bar
                  |*  }
                  |*  ```"#,
            ),
        ),
        (
            RsDocKind::OuterBlock,
            trim_margin(
                r#"/**
                  | *    foo
                  | *    ```
                  | *    code {
                  | *        bar
                  | *    }
                  | *    ```
                  | */"#,
            ),
            trim_margin(
                r#"foo
                  |```
                  |code {
                  |    bar
                  |}
                  |```"#,
            ),
        ),
        (
            RsDocKind::OuterBlock,
            trim_margin(
                r#"/**   foo
                  | *    ```
                  | *    code {
                  | *        bar
                  | *    }
                  | *    ```
                  | */"#,
            ),
            trim_margin(
                r#"  foo
                  |*    ```
                  |*    code {
                  |*        bar
                  |*    }
                  |*    ```"#,
            ),
        ),
        (
            RsDocKind::OuterBlock,
            "/** foo */".to_owned(),
            " foo ".to_owned(),
        ),
        (
            RsDocKind::OuterBlock,
            trim_margin(
                r#"/** foo
                  | *  bar */"#,
            ),
            "foo\n*  bar ".to_owned(),
        ),
        (
            RsDocKind::OuterBlock,
            trim_margin(
                r#"/**
                  | *  foo
                  | *  bar */"#,
            ),
            "foo\nbar ".to_owned(),
        ),
        (
            RsDocKind::OuterBlock,
            trim_margin(
                r#"/** foo
                  |bar * bar
                  |*/"#,
            ),
            " foo\nbar * bar".to_owned(),
        ),
        (
            RsDocKind::OuterBlock,
            trim_margin(
                r#"/**
                  |   ```
                  |   missing asterisk
                  |   ```
                  | */"#,
            ),
            trim_margin(
                r#"```
                  |missing asterisk
                  |```"#,
            ),
        ),
        (
            RsDocKind::Attr,
            "foo\nbar".to_owned(),
            "foo\nbar".to_owned(),
        ),
        (RsDocKind::Attr, " *foo1".to_owned(), " *foo1".to_owned()),
        (RsDocKind::Attr, "\n * foo2\n".to_owned(), "foo2".to_owned()),
        (
            RsDocKind::Attr,
            "\n * foo3\n * foo4\n ".to_owned(),
            "foo3\nfoo4".to_owned(),
        ),
        (
            RsDocKind::Attr,
            "\n  * foo5\n  * foo6\n  ".to_owned(),
            "foo5\nfoo6".to_owned(),
        ),
        (
            RsDocKind::Attr,
            "\n   * foo7\n * foo8\n ".to_owned(),
            "  * foo7\n* foo8".to_owned(),
        ),
        (
            RsDocKind::Attr,
            "\n  * foo9\n \n  *\n  *".to_owned(),
            "* foo9\n\n*\n*".to_owned(),
        ),
        (
            RsDocKind::Attr,
            "\n  * foo10\na\n  *\n  *".to_owned(),
            "  * foo10\na\n  *\n  *".to_owned(),
        ),
        (
            RsDocKind::Attr,
            "\n \n foo11\n".to_owned(),
            "foo11".to_owned(),
        ),
        (
            RsDocKind::Attr,
            "\n foo12\n ".to_owned(),
            "foo12".to_owned(),
        ),
    ]
}

fn test(_: &MethodContext<'_>) {
    for (index, (kind, comment, expected_content)) in data().into_iter().enumerate() {
        assert_eq!(
            expected_content,
            kind.remove_decoration(&comment).join("\n"),
            "{index}: {kind:?} \"{comment}\""
        );
    }
}

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(runner, "RsDocRemoveDecorationTest", [test]);
}
