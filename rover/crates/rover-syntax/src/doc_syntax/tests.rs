//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/doc/RsDocRemoveDecorationTest.kt

use super::*;
use crate::generated::SyntaxKind::{self, *};
use crate::green::{GreenElement, GreenNode, GreenToken};
use crate::lexer::{RsLexer, tokenize};

fn check_remove_decoration(kind: RsDocKind, comment: &str, expected: &str) {
    assert_eq!(
        kind.remove_decoration(comment).join("\n"),
        expected,
        "{kind:?} {comment:?}"
    );
}

#[test]
fn test_remove_decoration() {
    use RsDocKind::*;
    check_remove_decoration(InnerEol, "//! foo", "foo");
    check_remove_decoration(OuterEol, "/// foo", "foo");
    check_remove_decoration(OuterEol, "/// foo\n    /// bar", "foo\nbar");
    check_remove_decoration(OuterEol, "///   foo\n    ///   bar", "foo\nbar");
    check_remove_decoration(OuterEol, "///   foo\n    /// bar", "  foo\nbar");
    check_remove_decoration(
        OuterEol,
        "/// foo\n    /// ```\n    /// code {\n    ///     bar\n    /// }\n    /// ```",
        "foo\n```\ncode {\n    bar\n}\n```",
    );
    check_remove_decoration(
        OuterEol,
        "///   foo\n    ///   ```\n    ///   code {\n    ///       bar\n    ///   }\n    ///   ```",
        "foo\n```\ncode {\n    bar\n}\n```",
    );
    check_remove_decoration(
        OuterBlock,
        "/**\n     *  foo\n     *  bar\n     */",
        "foo\nbar",
    );
    check_remove_decoration(OuterBlock, "/** foo\n *  bar\n */", "foo\n*  bar");
    check_remove_decoration(
        InnerBlock,
        "/*!\n     *  foo\n     *  bar\n     */",
        "foo\nbar",
    );
    check_remove_decoration(InnerBlock, "/*! foo\n *  bar\n */", "foo\n*  bar");
    check_remove_decoration(
        OuterBlock,
        "/**\n     *  foo\n     *  ```\n     *  code {\n     *      bar\n     *  }\n     *  ```\n     */",
        "foo\n```\ncode {\n    bar\n}\n```",
    );
    check_remove_decoration(
        OuterBlock,
        "/** foo\n *  ```\n *  code {\n *      bar\n *  }\n *  ```\n */",
        "foo\n*  ```\n*  code {\n*      bar\n*  }\n*  ```",
    );
    check_remove_decoration(
        OuterBlock,
        "/**\n *    foo\n *    ```\n *    code {\n *        bar\n *    }\n *    ```\n */",
        "foo\n```\ncode {\n    bar\n}\n```",
    );
    check_remove_decoration(
        OuterBlock,
        "/**   foo\n *    ```\n *    code {\n *        bar\n *    }\n *    ```\n */",
        "  foo\n*    ```\n*    code {\n*        bar\n*    }\n*    ```",
    );
    check_remove_decoration(OuterBlock, "/** foo */", " foo ");
    check_remove_decoration(OuterBlock, "/** foo\n *  bar */", "foo\n*  bar ");
    check_remove_decoration(OuterBlock, "/**\n *  foo\n *  bar */", "foo\nbar ");
    check_remove_decoration(OuterBlock, "/** foo\nbar * bar\n*/", " foo\nbar * bar");
    check_remove_decoration(
        OuterBlock,
        "/**\n   ```\n   missing asterisk\n   ```\n */",
        "```\nmissing asterisk\n```",
    );
    check_remove_decoration(Attr, "foo\nbar", "foo\nbar");
    check_remove_decoration(Attr, " *foo1", " *foo1");
    check_remove_decoration(Attr, "\n * foo2\n", "foo2");
    check_remove_decoration(Attr, "\n * foo3\n * foo4\n ", "foo3\nfoo4");
    check_remove_decoration(Attr, "\n  * foo5\n  * foo6\n  ", "foo5\nfoo6");
    check_remove_decoration(Attr, "\n   * foo7\n * foo8\n ", "  * foo7\n* foo8");
    check_remove_decoration(Attr, "\n  * foo9\n \n  *\n  *", "* foo9\n\n*\n*");
    check_remove_decoration(Attr, "\n  * foo10\na\n  *\n  *", "  * foo10\na\n  *\n  *");
    check_remove_decoration(Attr, "\n \n foo11\n", "foo11");
    check_remove_decoration(Attr, "\n foo12\n ", "foo12");
}

#[test]
fn test_doc_kind() {
    assert_eq!(
        RsDocKind::of(OUTER_EOL_DOC_COMMENT),
        Some(RsDocKind::OuterEol)
    );
    assert_eq!(
        RsDocKind::of(INNER_BLOCK_DOC_COMMENT),
        Some(RsDocKind::InnerBlock)
    );
    assert_eq!(RsDocKind::of(EOL_COMMENT), None);
    assert!(RsDocKind::OuterBlock.is_block());
    assert_eq!(RsDocKind::InnerBlock.suffix(), "*/");
    assert_eq!(RsDocKind::OuterEol.suffix(), "");
    assert!(is_doc_comment_leaf_token(DOC_GAP));
    assert!(!is_doc_comment_leaf_token(DOC_CODE_SPAN));
    assert!(is_doc_composite_token_type(DOC_CODE_SPAN));
    assert!(is_doc_token_type(DOC_DATA));
    assert!(!is_doc_token_type(IDENTIFIER));
}

#[test]
fn test_doc_line() {
    let lines: Vec<RsDocLine<'_>> = RsDocLine::split_lines("a\n  b\n").collect();
    assert_eq!(lines.len(), 3);
    assert_eq!(lines[1].content(), "  b");
    assert!(!lines[1].is_last_line);
    assert!(lines[2].is_last_line);
    let trimmed = lines[1].trim_start();
    assert_eq!(trimmed.prefix(), "  ");
    assert_eq!(trimmed.content(), "b");
    assert_eq!(lines[1].count_start_whitespace(), 2);
    let removed = lines[1].mark_removed();
    assert!(removed.is_removed);
    assert_eq!(removed.suffix(), "  b");
    assert_eq!(lines[0].remove_suffix("a").content(), "");
    assert_eq!(lines[0].remove_prefix("x").content(), "a");
}

/// A stand-in for `RustParser.TypePathGenericArgs`: accepts paths made of identifiers, `::`,
/// generic brackets and commas.
fn test_path_parser(text: &str) -> Option<Vec<GreenElement>> {
    let tokens: Vec<(SyntaxKind, &str)> = tokenize(text, RsLexer::default()).collect();
    let is_path = matches!(
        tokens.first(),
        Some((IDENTIFIER | SELF | CRATE | SUPER | CSELF, _))
    ) && !matches!(tokens.last(), Some((COLONCOLON, _)))
        && tokens.iter().all(|(kind, _)| {
            matches!(
                kind,
                IDENTIFIER
                    | SELF
                    | CRATE
                    | SUPER
                    | CSELF
                    | COLONCOLON
                    | LT
                    | GT
                    | COMMA
                    | WHITE_SPACE
            )
        });
    is_path.then(|| {
        let children = tokens
            .into_iter()
            .map(|(kind, text)| GreenElement::from(GreenToken::new(kind.raw(), text)));
        vec![GreenNode::new(PATH.raw(), children).into()]
    })
}

fn parse_doc(kind: SyntaxKind, text: &str) -> GreenNode {
    let node = RsDocCommentElementType::do_parse_contents(kind, text, &test_path_parser).unwrap();
    assert_eq!(
        node.text(),
        text,
        "the doc tree must preserve the comment text"
    );
    assert_eq!(node.kind(), kind.raw());
    node
}

fn kind_of(element: &GreenElement) -> SyntaxKind {
    SyntaxKind::from_raw(element.kind()).unwrap()
}

/// IntelliJ's `DebugUtil.psiToString` format.
fn dump(node: &GreenNode) -> String {
    fn go(element: &GreenElement, depth: usize, out: &mut String) {
        let indent = "  ".repeat(depth);
        match element {
            GreenElement::Node(node) => {
                out.push_str(&format!("{indent}{:?}\n", kind_of(element)));
                for child in node.children() {
                    go(&child.element, depth + 1, out);
                }
            }
            GreenElement::Token(token) => {
                out.push_str(&format!(
                    "{indent}{:?}('{}')\n",
                    kind_of(element),
                    token.text().replace('\n', "\\n")
                ));
            }
        }
    }
    let mut out = String::new();
    go(&GreenElement::Node(node.clone()), 0, &mut out);
    out
}

/// The kinds and texts of the doc composite nodes and paths of the tree, in preorder.
fn doc_nodes(node: &GreenNode) -> Vec<(SyntaxKind, String)> {
    fn go(node: &GreenNode, out: &mut Vec<(SyntaxKind, String)>) {
        for child in node.children() {
            if let GreenElement::Node(child_node) = &child.element {
                out.push((kind_of(&child.element), child_node.text()));
                go(child_node, out);
            }
        }
    }
    let mut out = Vec::new();
    go(node, &mut out);
    out
}

fn nodes_of_kind(node: &GreenNode, kind: SyntaxKind) -> Vec<String> {
    doc_nodes(node)
        .into_iter()
        .filter(|(k, _)| *k == kind)
        .map(|(_, text)| text)
        .collect()
}

fn links(node: &GreenNode) -> Vec<String> {
    doc_nodes(node)
        .into_iter()
        .filter(|(kind, _)| {
            matches!(
                kind,
                DOC_INLINE_LINK
                    | DOC_SHORT_REFERENCE_LINK
                    | DOC_FULL_REFERENCE_LINK
                    | DOC_LINK_DEFINITION
                    | DOC_AUTO_LINK
            )
        })
        .map(|(_, text)| text)
        .collect()
}

#[test]
fn test_simple_tree() {
    let node = parse_doc(
        OUTER_EOL_DOC_COMMENT,
        "/// Hello *world* and [`Vec`]\n    /// ```rust\n    /// let x = 1;\n    /// ```",
    );
    assert_eq!(
        dump(&node),
        "\
OUTER_EOL_DOC_COMMENT
  DOC_GAP('///')
  WHITE_SPACE(' ')
  DOC_DATA('Hello ')
  DOC_EMPHASIS
    DOC_DATA('*world*')
  DOC_DATA(' and ')
  DOC_SHORT_REFERENCE_LINK
    DOC_DATA('[`')
    PATH
      IDENTIFIER('Vec')
    DOC_DATA('`]')
  WHITE_SPACE('\\n    ')
  DOC_GAP('///')
  WHITE_SPACE(' ')
  DOC_CODE_FENCE
    DOC_CODE_FENCE_START_END
      DOC_DATA('```')
    DOC_CODE_FENCE_LANG
      DOC_DATA('rust')
    WHITE_SPACE('\\n    ')
    DOC_GAP('///')
    WHITE_SPACE(' ')
    DOC_DATA('let x = 1;')
    WHITE_SPACE('\\n    ')
    DOC_GAP('///')
    WHITE_SPACE(' ')
    DOC_CODE_FENCE_START_END
      DOC_DATA('```')
"
    );
}

#[test]
fn test_block_doc_tree() {
    let node = parse_doc(OUTER_BLOCK_DOC_COMMENT, "/**\n * # Title\n *\n * Text\n */");
    assert_eq!(
        dump(&node),
        "\
OUTER_BLOCK_DOC_COMMENT
  DOC_GAP('/**')
  WHITE_SPACE('\\n ')
  DOC_GAP('*')
  WHITE_SPACE(' ')
  DOC_ATX_HEADING
    DOC_DATA('# Title')
  WHITE_SPACE('\\n ')
  DOC_GAP('*')
  WHITE_SPACE('\\n ')
  DOC_GAP('*')
  WHITE_SPACE(' ')
  DOC_DATA('Text')
  WHITE_SPACE('\\n ')
  DOC_GAP('*/')
"
    );
}

#[test]
fn test_text_is_preserved() {
    let comments = [
        (OUTER_EOL_DOC_COMMENT, "///"),
        (OUTER_EOL_DOC_COMMENT, "/// "),
        (INNER_EOL_DOC_COMMENT, "//! a\n//! b\n  //!   c"),
        (OUTER_BLOCK_DOC_COMMENT, "/**/"),
        (OUTER_BLOCK_DOC_COMMENT, "/** */"),
        (OUTER_BLOCK_DOC_COMMENT, "/**\n   \n * foo\n */"),
        (OUTER_BLOCK_DOC_COMMENT, "/**\n\n\n */"),
        (
            INNER_BLOCK_DOC_COMMENT,
            "/*!\n * a *b* `c`\n * > quote [x]\n *   - item\n */",
        ),
        (OUTER_BLOCK_DOC_COMMENT, "/** unterminated"),
        (
            OUTER_EOL_DOC_COMMENT,
            "/// <div>\n/// html\n/// </div>\n///\n/// text",
        ),
        (
            OUTER_EOL_DOC_COMMENT,
            "/// [a]: b\n/// [c]: <d> \"e\"\n/// [a] [c]",
        ),
        (OUTER_EOL_DOC_COMMENT, "/// ```\n/// unclosed\n///"),
        (
            OUTER_EOL_DOC_COMMENT,
            "/// * a\n///   * b\n///\n///     code\n/// 1. c",
        ),
        (OUTER_EOL_DOC_COMMENT, "/// Привет, *мир*! [ссылка](путь)"),
        (OUTER_EOL_DOC_COMMENT, "/// a\r\n/// b"),
    ];
    for (kind, text) in comments {
        parse_doc(kind, text);
    }
}

#[test]
fn test_headings() {
    let node = parse_doc(
        OUTER_EOL_DOC_COMMENT,
        "/// This is Setext level 1 header!
/// ==============================
///
/// This is Setext level 2 header!
/// ------------------------------
///
/// # foo
/// ## foo
/// ###### foo
/// ####### foo
/// #5 bolt
/// #hashtag
/// #\tthere is tab here
/// \\## foo
///  ### foo
///   ## foo
///    # foo
///     # not a header
/// totally # not a header
/// ##
/// #",
    );
    assert_eq!(
        nodes_of_kind(&node, DOC_SETEXT_HEADING),
        vec![
            "This is Setext level 1 header!\n/// ==============================",
            "This is Setext level 2 header!\n/// ------------------------------",
        ]
    );
    assert_eq!(
        nodes_of_kind(&node, DOC_ATX_HEADING),
        vec![
            "# foo",
            "## foo",
            "###### foo",
            "#\tthere is tab here",
            " ### foo",
            "  ## foo",
            "   # foo",
            "##",
            "#",
        ]
    );
    assert_eq!(
        nodes_of_kind(&node, DOC_CODE_BLOCK),
        vec!["    # not a header"]
    );

    let node = parse_doc(OUTER_BLOCK_DOC_COMMENT, "/** # foo */");
    assert_eq!(nodes_of_kind(&node, DOC_ATX_HEADING), vec![" # foo "]);

    let node = parse_doc(OUTER_EOL_DOC_COMMENT, "/// # header `code` *emphasis*");
    assert_eq!(
        doc_nodes(&node),
        vec![
            (DOC_ATX_HEADING, "# header `code` *emphasis*".to_owned()),
            (DOC_CODE_SPAN, "`code`".to_owned()),
            (DOC_EMPHASIS, "*emphasis*".to_owned()),
        ]
    );
}

#[test]
fn test_links() {
    let node = parse_doc(
        OUTER_EOL_DOC_COMMENT,
        r#"/// [link](/uri "title")
/// [link](/uri)
/// [link]()
/// [link](<>)
/// [link](/my uri)
/// [link](</my uri>)
/// [link](\(foo\))
/// [link](<foo(and(bar))>)
/// [link](/url 'title')
/// [link](/url (title))
/// [link](/url "title \"&quot;")
/// [link \[bar](/uri)
/// *[foo*](/uri)
/// [foo *bar](baz*)
/// [foo][bar]
/// [link \[bar][ref]
/// *[foo*][ref]
/// [foo][]
/// [foo]
/// [vec[]]
/// [vec[][][]]
/// [box<[T]>]
///
/// [multiline
/// short link]
///
/// [bar]: /url "title"
/// [ref]: /uri
/// [multiline]:
/// foobar"#,
    );
    assert_eq!(
        links(&node),
        vec![
            r#"[link](/uri "title")"#,
            "[link](/uri)",
            "[link]()",
            "[link](<>)",
            "[link](/my uri)",
            "[link](</my uri>)",
            r"[link](\(foo\))",
            "[link](<foo(and(bar))>)",
            "[link](/url 'title')",
            "[link](/url (title))",
            r#"[link](/url "title \"&quot;")"#,
            r"[link \[bar](/uri)",
            "[foo*](/uri)",
            "[foo *bar](baz*)",
            "[foo][bar]",
            r"[link \[bar][ref]",
            "[foo*][ref]",
            "[foo][]",
            "[foo]",
            "[T]",
            "[multiline\n/// short link]",
            r#"[bar]: /url "title""#,
            "[ref]: /uri",
            "[multiline]:\n/// foobar",
        ]
    );
    assert!(nodes_of_kind(&node, DOC_EMPHASIS).is_empty());
    assert_eq!(
        nodes_of_kind(&node, DOC_LINK_TITLE),
        vec![
            "\"title\"",
            "'title'",
            "(title)",
            r#""title \"&quot;""#,
            "\"title\"",
        ]
    );
    assert_eq!(
        nodes_of_kind(&node, DOC_LINK_LABEL),
        vec![
            "[bar]",
            "[ref]",
            "[ref]",
            "[foo]",
            "[multiline\n/// short link]",
            "[bar]",
            "[ref]",
            "[multiline]",
        ]
    );
    // `[foo]`, `[T]` and the destination `foobar` are intra-doc links to Rust paths.
    assert_eq!(nodes_of_kind(&node, PATH), vec!["foo", "T", "foobar"]);
}

#[test]
fn test_link_with_emphasis_inside() {
    let node = parse_doc(OUTER_EOL_DOC_COMMENT, "/// [link *foo **bar** `#`*](/uri)");
    assert_eq!(
        doc_nodes(&node),
        vec![
            (DOC_INLINE_LINK, "[link *foo **bar** `#`*](/uri)".to_owned()),
            (DOC_LINK_TEXT, "[link *foo **bar** `#`*]".to_owned()),
            (DOC_EMPHASIS, "*foo **bar** `#`*".to_owned()),
            (DOC_STRONG, "**bar**".to_owned()),
            (DOC_CODE_SPAN, "`#`".to_owned()),
            (DOC_LINK_DESTINATION, "/uri".to_owned()),
        ]
    );
}

#[test]
fn test_emphasis_and_strong() {
    let node = parse_doc(
        OUTER_EOL_DOC_COMMENT,
        "/// *emphasis*, and _also emphasis_\n/// **strong emphasis**, and __also strong emphasis__\n/// snake_case_name a * b ***both***",
    );
    assert_eq!(
        nodes_of_kind(&node, DOC_EMPHASIS),
        vec!["*emphasis*", "_also emphasis_", "***both***"]
    );
    assert_eq!(
        nodes_of_kind(&node, DOC_STRONG),
        vec![
            "**strong emphasis**",
            "__also strong emphasis__",
            "**both**",
        ]
    );
}

#[test]
fn test_code_spans() {
    let node = parse_doc(
        OUTER_EOL_DOC_COMMENT,
        "/// `foo`\n/// `foo\\`bar`\n///\n/// `multiline\n/// code span`\n///\n/// `foo` `bar` ``a`b``",
    );
    assert_eq!(
        nodes_of_kind(&node, DOC_CODE_SPAN),
        vec![
            "`foo`",
            "`foo\\`",
            "`multiline\n/// code span`",
            "`foo`",
            "`bar`",
            "``a`b``",
        ]
    );
}

#[test]
fn test_code_fences() {
    let node = parse_doc(OUTER_EOL_DOC_COMMENT, "/// ```foo\n/// bar\n/// ```");
    assert_eq!(
        nodes_of_kind(&node, DOC_CODE_FENCE),
        vec!["```foo\n/// bar\n/// ```"]
    );
    assert_eq!(
        nodes_of_kind(&node, DOC_CODE_FENCE_START_END),
        vec!["```", "```"]
    );
    assert_eq!(nodes_of_kind(&node, DOC_CODE_FENCE_LANG), vec!["foo"]);

    let node = parse_doc(
        OUTER_EOL_DOC_COMMENT,
        "/// ~~~md\n/// # Not a header\n/// ```\n/// nesting\n/// ```\n/// ~~~",
    );
    assert_eq!(nodes_of_kind(&node, DOC_CODE_FENCE).len(), 1);
    assert!(nodes_of_kind(&node, DOC_ATX_HEADING).is_empty());
    assert_eq!(
        nodes_of_kind(&node, DOC_CODE_FENCE_START_END),
        vec!["~~~", "~~~"]
    );

    let node = parse_doc(OUTER_EOL_DOC_COMMENT, "/// ```\n/// foo\n/// ~~~\n/// bar");
    assert_eq!(
        nodes_of_kind(&node, DOC_CODE_FENCE),
        vec!["```\n/// foo\n/// ~~~\n/// bar"]
    );
    assert_eq!(nodes_of_kind(&node, DOC_CODE_FENCE_START_END), vec!["```"]);

    let node = parse_doc(
        OUTER_EOL_DOC_COMMENT,
        "/// ```\n/// code\n/// ```\n/// # header",
    );
    assert_eq!(nodes_of_kind(&node, DOC_ATX_HEADING), vec!["# header"]);

    let node = parse_doc(
        OUTER_BLOCK_DOC_COMMENT,
        "/**\n    ```\n    missing asterisk\n    ```\n */",
    );
    assert_eq!(
        nodes_of_kind(&node, DOC_CODE_FENCE),
        vec!["```\n    missing asterisk\n    ```"]
    );

    // The indentation of the fences belongs to them, as in `intellij-markdown`
    let node = parse_doc(
        OUTER_EOL_DOC_COMMENT,
        "/// foo\n///    ```rust\n///    let a = 0;\n///  ```",
    );
    assert_eq!(
        nodes_of_kind(&node, DOC_CODE_FENCE),
        vec!["   ```rust\n///    let a = 0;\n///  ```"]
    );
    assert_eq!(
        nodes_of_kind(&node, DOC_CODE_FENCE_START_END),
        vec!["   ```", " ```"]
    );
    assert_eq!(nodes_of_kind(&node, DOC_CODE_FENCE_LANG), vec!["rust"]);
}

#[test]
fn test_lists_and_quotes() {
    let node = parse_doc(
        OUTER_EOL_DOC_COMMENT,
        "/// - [`Foo`]: the foo\n/// - item with `code`\n///\n///   ```\n///   in item\n///   ```\n/// > quoted *text*\n/// > # heading",
    );
    assert_eq!(links(&node), vec!["[`Foo`]"]);
    assert_eq!(nodes_of_kind(&node, PATH), vec!["Foo"]);
    assert_eq!(nodes_of_kind(&node, DOC_CODE_SPAN), vec!["`code`"]);
    assert_eq!(
        nodes_of_kind(&node, DOC_CODE_FENCE),
        vec!["```\n///   in item\n///   ```"]
    );
    assert_eq!(nodes_of_kind(&node, DOC_EMPHASIS), vec!["*text*"]);
    assert_eq!(nodes_of_kind(&node, DOC_ATX_HEADING), vec!["# heading"]);
}

#[test]
fn test_html_and_autolinks() {
    let node = parse_doc(
        OUTER_EOL_DOC_COMMENT,
        "/// <div class=\"warning\">\n/// *not emphasis*\n/// </div>\n///\n/// <https://example.com> and <a href=\"x\">*em*</a> <foo@bar.com>",
    );
    assert_eq!(
        nodes_of_kind(&node, DOC_HTML_BLOCK),
        vec!["<div class=\"warning\">\n/// *not emphasis*\n/// </div>"]
    );
    assert_eq!(
        nodes_of_kind(&node, DOC_AUTO_LINK),
        vec!["<https://example.com>", "<foo@bar.com>"]
    );
    assert_eq!(nodes_of_kind(&node, DOC_EMPHASIS), vec!["*em*"]);
}

#[test]
fn test_intra_doc_link_paths() {
    let node = parse_doc(
        OUTER_EOL_DOC_COMMENT,
        "/// [rust path]: foo::bar\n/// [rust path generics]: Vec<Struct>\n/// [fn@func] [`Self::new()`] [mac!] [Foo#anchor] [#anchor] [a/b] [defined]\n///\n/// [defined]: Target",
    );
    assert_eq!(
        nodes_of_kind(&node, PATH),
        vec![
            "foo::bar",
            "Vec<Struct>",
            "func",
            "Self::new",
            "mac",
            "Foo",
            "Target"
        ]
    );
    let short_links: Vec<(SyntaxKind, String)> = doc_nodes(&node)
        .into_iter()
        .filter(|(kind, _)| *kind == DOC_SHORT_REFERENCE_LINK)
        .collect();
    assert_eq!(short_links.len(), 7);
    let defined = doc_nodes(&node);
    let defined_index = defined
        .iter()
        .position(|(_, text)| text == "[defined]")
        .unwrap();
    assert_eq!(
        defined[defined_index + 1].0,
        DOC_LINK_LABEL,
        "defined labels are not parsed as paths"
    );
}

#[test]
fn test_link_destination_parser() {
    let parse = |text: &str| -> String {
        RsDocLinkDestinationParser::parse(text, &test_path_parser)
            .iter()
            .map(|element| {
                format!(
                    "{:?}({})",
                    kind_of(element),
                    match element {
                        GreenElement::Node(node) => node.text(),
                        GreenElement::Token(token) => token.text().to_owned(),
                    }
                )
            })
            .collect::<Vec<_>>()
            .join(" ")
    };
    assert_eq!(parse("foo::bar"), "PATH(foo::bar)");
    assert_eq!(parse("`foo`"), "DOC_DATA(`) PATH(foo) DOC_DATA(`)");
    assert_eq!(parse("fn@foo"), "DOC_DATA(fn@) PATH(foo)");
    assert_eq!(parse("foo!()"), "PATH(foo) DOC_DATA(!())");
    assert_eq!(parse("foo()"), "PATH(foo) DOC_DATA(())");
    assert_eq!(parse("Foo#method"), "PATH(Foo) DOC_DATA(#method)");
    assert_eq!(parse("unknown@foo"), "DOC_DATA(unknown@foo)");
    assert_eq!(parse("a#b#c"), "DOC_DATA(a#b#c)");
    assert_eq!(parse("#anchor"), "DOC_DATA(#anchor)");
    assert_eq!(parse("../foo.html"), "DOC_DATA(../foo.html)");
    assert_eq!(parse("``"), "DOC_DATA(``)");
    assert_eq!(parse("foo-bar"), "DOC_DATA(foo-bar)");

    let short = |text: &str| {
        RsDocLinkDestinationParser::parse_short_link(text, &test_path_parser)
            .map(|elements| elements.len())
    };
    assert_eq!(short("[ `Foo` ]"), Some(3));
    assert_eq!(short("[Foo]"), Some(3));
    assert_eq!(short("[]"), None);
    assert_eq!(short("[ ]"), None);
    assert_eq!(short("[x][]"), None);
}

#[test]
fn test_markdown_link_definitions() {
    let document = MarkdownDocument::parse("[Foo  Bar]: /url\n\ntext");
    assert!(document.has_link_definition("[foo bar]"));
    assert!(!document.has_link_definition("[foo]"));
}

#[test]
fn test_doc_parsing_fuzzy() {
    let alphabet: Vec<char> = "ab `*_[]()<>:#!\\\"'-=~>/\n\t1.é".chars().collect();
    let mut seed = 0x1234_5678_9abc_def1u64;
    let mut next = |bound: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % bound as u64) as usize
    };
    for _ in 0..3000 {
        let length = next(40);
        let body: String = (0..length)
            .map(|_| alphabet[next(alphabet.len())])
            .collect();
        let (kind, text) = match next(4) {
            0 => (
                OUTER_EOL_DOC_COMMENT,
                format!("///{}", body.replace('\n', "\n///")),
            ),
            1 => (
                INNER_EOL_DOC_COMMENT,
                format!("//!{}", body.replace('\n', "\n  //!")),
            ),
            2 => (
                OUTER_BLOCK_DOC_COMMENT,
                format!("/**{}*/", body.replace("*/", "")),
            ),
            _ => (
                INNER_BLOCK_DOC_COMMENT,
                format!("/*!{}", body.replace("*/", "")),
            ),
        };
        parse_doc(kind, &text);
    }
}
