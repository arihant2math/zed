use rover_syntax::literal::MacroBraces;
use rover_syntax::parser::create_rust_psi_builder;
use serde_json::json;

use super::*;
use crate::macros::proc::ProMacroExpanderVersion;
use crate::macros::range_map::{MappedTextRange, RangeMap};

fn parse(code: &str) -> MappedSubtree {
    create_rust_psi_builder(code).parse_subtree(0, 0)
}

#[track_caller]
fn check_parser(code: &str, expected: &str) {
    let subtree = parse(code).subtree;
    let version = ProMacroExpanderVersion::EncodeCloseSpanVersion;
    assert_eq!(
        FlatTree::from_subtree(&subtree, version)
            .to_token_tree(version)
            .unwrap(),
        subtree
    );
    let expected = expected
        .lines()
        .skip_while(|line| line.trim().is_empty())
        .collect::<Vec<_>>();
    let indent = expected[0].len() - expected[0].trim_start().len();
    let expected = expected
        .iter()
        .map(|line| line.get(indent..).unwrap_or("").trim_end())
        .collect::<Vec<_>>()
        .join("\n");
    assert_eq!(subtree.to_debug_string(), expected.trim_end(), "{code}");
}

#[test]
fn parser_punct() {
    check_parser(
        ".",
        "
        SUBTREE $
          PUNCT   . [alone] 0
    ",
    );
    check_parser(
        "..",
        "
        SUBTREE $
          PUNCT   . [joint] 0
          PUNCT   . [alone] 1
    ",
    );
    check_parser(
        "...",
        "
        SUBTREE $
          PUNCT   . [joint] 0
          PUNCT   . [joint] 1
          PUNCT   . [alone] 2
    ",
    );
    check_parser(
        ".. .",
        "
        SUBTREE $
          PUNCT   . [joint] 0
          PUNCT   . [alone] 1
          PUNCT   . [alone] 2
    ",
    );
    check_parser(
        ".foo",
        "
        SUBTREE $
          PUNCT   . [alone] 0
          IDENT   foo 1
    ",
    );
    check_parser(
        ":::",
        "
        SUBTREE $
          PUNCT   : [joint] 0
          PUNCT   : [joint] 1
          PUNCT   : [alone] 2
    ",
    );
}

#[test]
fn parser_empty_subtrees() {
    check_parser("()", "SUBTREE () 0");
    check_parser("{}", "SUBTREE {} 0");
    check_parser("[]", "SUBTREE [] 0");
}

#[test]
fn parser_literals() {
    check_parser(
        r#"."foo""#,
        r#"
        SUBTREE $
          PUNCT   . [alone] 0
          LITERAL "foo" 1
    "#,
    );
    check_parser(
        r#".r"foo""#,
        r#"
        SUBTREE $
          PUNCT   . [alone] 0
          LITERAL r"foo" 1
    "#,
    );
    check_parser(
        r##".r#"foo"#"##,
        r##"
        SUBTREE $
          PUNCT   . [alone] 0
          LITERAL r#"foo"# 1
    "##,
    );
    check_parser(
        "1",
        "
        SUBTREE $
          LITERAL 1 0
    ",
    );
    check_parser(
        "-1",
        "
        SUBTREE $
          PUNCT   - [alone] 0
          LITERAL 1 1
    ",
    );
    check_parser(
        "1i32",
        "
        SUBTREE $
          LITERAL 1i32 0
    ",
    );
    check_parser(
        "1f32",
        "
        SUBTREE $
          LITERAL 1f32 0
    ",
    );
    check_parser(
        "1.2",
        "
        SUBTREE $
          LITERAL 1.2 0
    ",
    );
    check_parser(
        "1.2 ",
        "
        SUBTREE $
          LITERAL 1.2 0
    ",
    );
    check_parser(
        "1.2f64",
        "
        SUBTREE $
          LITERAL 1.2f64 0
    ",
    );
    check_parser(
        "1.2e-1",
        "
        SUBTREE $
          LITERAL 1.2e-1 0
    ",
    );
    check_parser(
        "'f'",
        "
        SUBTREE $
          LITERAL 'f' 0
    ",
    );
    check_parser(
        "1.0 foo bar",
        "
        SUBTREE $
          LITERAL 1.0 0
          IDENT   foo 1
          IDENT   bar 2
    ",
    );
}

#[test]
fn parser_lifetimes() {
    check_parser(
        "'foo",
        "
        SUBTREE $
          PUNCT   ' [joint] 0
          IDENT   foo 1
    ",
    );
    check_parser(
        "'foo 'bar",
        "
        SUBTREE $
          PUNCT   ' [joint] 0
          IDENT   foo 1
          PUNCT   ' [joint] 2
          IDENT   bar 3
    ",
    );
    check_parser(
        ".'foo",
        "
        SUBTREE $
          PUNCT   . [alone] 0
          PUNCT   ' [joint] 1
          IDENT   foo 2
    ",
    );
}

#[test]
fn parser_nested_subtrees() {
    check_parser(
        ".(.).",
        "
        SUBTREE $
          PUNCT   . [alone] 0
          SUBTREE () 1
            PUNCT   . [joint] 2
          PUNCT   . [alone] 3
    ",
    );
    check_parser(
        ".(.{.[].}.)",
        "
        SUBTREE $
          PUNCT   . [alone] 0
          SUBTREE () 1
            PUNCT   . [alone] 2
            SUBTREE {} 3
              PUNCT   . [alone] 4
              SUBTREE [] 5
              PUNCT   . [joint] 6
            PUNCT   . [joint] 7
    ",
    );
    check_parser(
        ". ( . { . [ ] . } . ) .",
        "
        SUBTREE $
          PUNCT   . [alone] 0
          SUBTREE () 1
            PUNCT   . [alone] 2
            SUBTREE {} 3
              PUNCT   . [alone] 4
              SUBTREE [] 5
              PUNCT   . [alone] 6
            PUNCT   . [alone] 7
          PUNCT   . [alone] 8
    ",
    );
}

#[test]
fn parser_unbalanced_delimiters() {
    check_parser(
        "(",
        "
        SUBTREE $
          PUNCT   ( [alone] 1
    ",
    );
    check_parser(
        "(.",
        "
        SUBTREE $
          PUNCT   ( [alone] 2
          PUNCT   . [alone] 1
    ",
    );
    check_parser(
        ")",
        "
        SUBTREE $
          PUNCT   ) [alone] 0
    ",
    );
    check_parser(
        ".)",
        "
        SUBTREE $
          PUNCT   . [joint] 0
          PUNCT   ) [alone] 1
    ",
    );
    check_parser(
        "{(.}",
        "
        SUBTREE $
          PUNCT   { [alone] 5
          PUNCT   ( [alone] 4
          PUNCT   . [joint] 2
          PUNCT   } [alone] 3
    ",
    );
    check_parser(
        "{.)}",
        "
        SUBTREE {} 0
          PUNCT   . [joint] 1
          PUNCT   ) [joint] 2
    ",
    );
}

#[test]
fn parser_identifiers() {
    check_parser(
        "_",
        "
        SUBTREE $
          IDENT   _ 0
    ",
    );
    check_parser(
        "._",
        "
        SUBTREE $
          PUNCT   . [alone] 0
          IDENT   _ 1
    ",
    );
    check_parser(
        "abstract become do final override priv typeof unsized virtual",
        "
        SUBTREE $
          IDENT   abstract 0
          IDENT   become 1
          IDENT   do 2
          IDENT   final 3
          IDENT   override 4
          IDENT   priv 5
          IDENT   typeof 6
          IDENT   unsized 7
          IDENT   virtual 8
    ",
    );
}

#[track_caller]
fn check_json(code: &str, expected: serde_json::Value) {
    let subtree = parse(code).subtree;
    let version = ProMacroExpanderVersion::EncodeCloseSpanVersion;
    let actual_json = serde_json::to_string(&FlatTree::from_subtree(&subtree, version)).unwrap();
    let actual: serde_json::Value = serde_json::from_str(&actual_json).unwrap();
    assert_eq!(actual, expected, "{code}");
    let keys: Vec<&String> = actual.as_object().unwrap().keys().collect();
    assert_eq!(
        keys,
        ["ident", "literal", "punct", "subtree", "text", "token_tree"]
    );
    assert!(actual_json.starts_with(r#"{"subtree":"#), "{actual_json}");
    let deserialized: FlatTree = serde_json::from_str(&actual_json).unwrap();
    assert_eq!(deserialized.to_token_tree(version).unwrap(), subtree);
}

#[test]
fn flat_tree_json() {
    check_json(
        ".",
        json!({
            "subtree": [4294967295u32, 4294967295u32, 0, 0, 1],
            "literal": [],
            "punct": [0, 46, 0],
            "ident": [],
            "token_tree": [2],
            "text": []
        }),
    );
    check_json(
        "..",
        json!({
            "subtree": [4294967295u32, 4294967295u32, 0, 0, 2],
            "literal": [],
            "punct": [0, 46, 1, 1, 46, 0],
            "ident": [],
            "token_tree": [2, 6],
            "text": []
        }),
    );
    check_json(
        ".foo",
        json!({
            "subtree": [4294967295u32, 4294967295u32, 0, 0, 2],
            "literal": [],
            "punct": [0, 46, 0],
            "ident": [1, 0],
            "token_tree": [2, 3],
            "text": ["foo"]
        }),
    );
    check_json(
        ":::",
        json!({
            "subtree": [4294967295u32, 4294967295u32, 0, 0, 3],
            "literal": [],
            "punct": [0, 58, 1, 1, 58, 1, 2, 58, 0],
            "ident": [],
            "token_tree": [2, 6, 10],
            "text": []
        }),
    );
    check_json(
        r#". asd .. "asd" ..."#,
        json!({
            "subtree": [4294967295u32, 4294967295u32, 0, 0, 8],
            "literal": [4, 1],
            "punct": [0, 46, 0, 2, 46, 1, 3, 46, 0, 5, 46, 1, 6, 46, 1, 7, 46, 0],
            "ident": [1, 0],
            "token_tree": [2, 3, 6, 10, 1, 14, 18, 22],
            "text": ["asd", "\"asd\""]
        }),
    );
    check_json(
        "{}",
        json!({
            "subtree": [0, 4294967295u32, 2, 0, 0],
            "literal": [],
            "punct": [],
            "ident": [],
            "token_tree": [],
            "text": []
        }),
    );
    check_json(
        "[]",
        json!({
            "subtree": [0, 4294967295u32, 3, 0, 0],
            "literal": [],
            "punct": [],
            "ident": [],
            "token_tree": [],
            "text": []
        }),
    );
    check_json(
        "()",
        json!({
            "subtree": [0, 4294967295u32, 1, 0, 0],
            "literal": [],
            "punct": [],
            "ident": [],
            "token_tree": [],
            "text": []
        }),
    );
    check_json(
        "(..)",
        json!({
            "subtree": [0, 4294967295u32, 1, 0, 2],
            "literal": [],
            "punct": [1, 46, 1, 2, 46, 1],
            "ident": [],
            "token_tree": [2, 6],
            "text": []
        }),
    );
    check_json(
        "([{.}])",
        json!({
            "subtree": [0, 4294967295u32, 1, 0, 1, 1, 4294967295u32, 3, 1, 2, 2, 4294967295u32, 2, 2, 3],
            "literal": [],
            "punct": [3, 46, 1],
            "ident": [],
            "token_tree": [4, 8, 2],
            "text": []
        }),
    );
}

#[test]
fn flat_tree_without_close_span() {
    let subtree = parse("foo!(a, [b] 1)").subtree;
    let version = ProMacroExpanderVersion::VersionCheckVersion;
    let flat = FlatTree::from_subtree(&subtree, version);
    assert_eq!(flat.subtree.len() % 4, 0);
    assert_eq!(&flat.subtree[..4], &[u32::MAX, 0, 0, 3]);
    assert_eq!(flat.to_token_tree(version).unwrap(), subtree);
    assert_eq!(
        flat.to_token_tree(ProMacroExpanderVersion::NoVersionCheckVersion)
            .unwrap(),
        subtree
    );
}

#[test]
fn flat_tree_with_extended_leaf_data() {
    let subtree =
        parse(r###"r#foo bar "a\"b" 1u8 2.5f32 3_ 'c' b'd' b"e" r#"f"# br##"g"## c"h" cr"i""###)
            .subtree;
    let version = ProMacroExpanderVersion::HashedAstId;
    let flat = FlatTree::from_subtree(&subtree, version);
    assert_eq!(&flat.ident, &[0, 0, 1, 1, 1, 0]);
    assert_eq!(
        &flat.literal[..12],
        &[2, 2, 5, u32::MAX, 3, 3, 3, 4, 4, 5, 4, 6]
    );
    assert_eq!(
        &flat.text[..7],
        &["foo", "bar", "a\\\"b", "1", "u8", "2.5", "f32"]
    );
    assert_eq!(&flat.literal[28..32], &[9, 11, 6 | 1 << 8, u32::MAX]);
    assert_eq!(&flat.literal[32..36], &[10, 12, 8 | 2 << 8, u32::MAX]);
    assert_eq!(flat.to_token_tree(version).unwrap(), subtree);
}

#[test]
fn flat_tree_interns_strings_and_ignores_unknown_fields() {
    let flat: FlatTree = serde_json::from_str(
        r#"{"subtree":[4294967295,4294967295,0,0,2],"ident":[0,0,1,0],"token_tree":[3,7],"text":["a"],"span_data_table":[]}"#,
    )
    .unwrap();
    let subtree = flat
        .to_token_tree(ProMacroExpanderVersion::EncodeCloseSpanVersion)
        .unwrap();
    assert_eq!(
        subtree.to_debug_string(),
        "SUBTREE $\n  IDENT   a 0\n  IDENT   a 1"
    );
    let flat2 = FlatTree::from_subtree(&subtree, ProMacroExpanderVersion::EncodeCloseSpanVersion);
    assert_eq!(flat2.text, ["a"]);
}

#[test]
fn flat_tree_rejects_malformed_input() {
    let version = ProMacroExpanderVersion::EncodeCloseSpanVersion;
    let bad_kind = FlatTree {
        subtree: vec![0, 0, 7, 0, 0],
        ..FlatTree::default()
    };
    assert_eq!(
        bad_kind.to_token_tree(version),
        Err(InvalidFlatTree::UnknownDelimiterKind(7))
    );
    let bad_index = FlatTree {
        subtree: vec![0, 0, 0, 0, 1],
        token_tree: vec![0b111],
        ..FlatTree::default()
    };
    assert_eq!(
        bad_index.to_token_tree(version),
        Err(InvalidFlatTree::OutOfBounds(2))
    );
    let self_reference = FlatTree {
        subtree: vec![0, 0, 0, 0, 1],
        token_tree: vec![0],
        ..FlatTree::default()
    };
    assert_eq!(
        self_reference.to_token_tree(version),
        Err(InvalidFlatTree::InvalidSubtreeReference(0))
    );
    assert_eq!(
        FlatTree::default().to_token_tree(version),
        Err(InvalidFlatTree::NoRoot)
    );
}

#[test]
fn parser_maps_tokens_to_source() {
    let MappedSubtree { subtree, token_map } =
        create_rust_psi_builder("foo ( 1 /* c */, x)").parse_subtree(10, 0);
    assert_eq!(subtree.delimiter, None);
    assert_eq!(
        token_map.get(0),
        Some(&TokenMetadata::Token {
            start_offset: 10,
            right_trivia: " ".into(),
            origin: Leaf::Ident(Ident {
                text: "foo".into(),
                id: 0
            }),
        })
    );
    assert_eq!(
        token_map.get(1),
        Some(&TokenMetadata::Delimiter {
            open: DelimiterPart {
                start_offset: 14,
                right_trivia: " ".into()
            },
            close: Some(DelimiterPart {
                start_offset: 28,
                right_trivia: "".into()
            }),
            origin_kind: MacroBraces::Parens,
        })
    );
    assert_eq!(
        token_map.get(2),
        Some(&TokenMetadata::Token {
            start_offset: 16,
            right_trivia: " /* c */".into(),
            origin: Leaf::Literal(Literal {
                text: "1".into(),
                id: 2
            }),
        })
    );
    assert_eq!(token_map.get(-1), None);
    assert_eq!(token_map.get(5), None);
}

#[test]
fn mapped_subtree_round_trips_to_source_text() {
    let code = "fn foo(x: i32) -> u8 { let y = x + 1; y as u8 }";
    let mapped = parse(code);
    let (text, ranges) = mapped.to_mapped_text();
    assert_eq!(text, code);
    assert_eq!(
        ranges,
        RangeMap::from_range(MappedTextRange::new(0, 0, code.len() as u32))
    );
}

#[test]
fn mapped_subtree_adds_spaces_between_unmapped_tokens() {
    let subtree = Subtree::new(
        Some(Delimiter {
            id: -1,
            kind: MacroBraces::Braces,
        }),
        vec![
            Leaf::Ident(Ident {
                text: "a".into(),
                id: -1,
            })
            .into(),
            Leaf::Punct(Punct {
                char: ':',
                spacing: Spacing::Joint,
                id: -1,
            })
            .into(),
            Leaf::Punct(Punct {
                char: ':',
                spacing: Spacing::Alone,
                id: -1,
            })
            .into(),
            Leaf::Literal(Literal {
                text: "1".into(),
                id: -1,
            })
            .into(),
        ],
    );
    let (text, ranges) = MappedSubtree::new(subtree, TokenMap::default()).to_mapped_text();
    assert_eq!(text, "{a :: 1 }");
    assert!(ranges.is_empty());
}

#[test]
fn mapped_subtree_recovers_ids_of_puncts_and_delimiters() {
    let source = "foo(a, b)";
    let MappedSubtree { subtree, token_map } = parse(source);
    // Ids of puncts and delimiters are lost on the server side
    let strip = |tt: &TokenTree| -> TokenTree {
        match tt {
            TokenTree::Leaf(Leaf::Punct(p)) => Leaf::Punct(Punct { id: -1, ..*p }).into(),
            TokenTree::Subtree(s) => Subtree::new(
                s.delimiter.map(|d| Delimiter { id: -1, ..d }),
                s.token_trees
                    .iter()
                    .map(|tt| match tt {
                        TokenTree::Leaf(Leaf::Punct(p)) => {
                            Leaf::Punct(Punct { id: -1, ..*p }).into()
                        }
                        other => other.clone(),
                    })
                    .collect(),
            )
            .into(),
            other => other.clone(),
        }
    };
    let stripped = Subtree::new(None, subtree.token_trees.iter().map(strip).collect());
    let (text, ranges) = MappedSubtree::new(stripped, token_map).to_mapped_text();
    assert_eq!(text, source);
    assert_eq!(
        ranges,
        RangeMap::from_range(MappedTextRange::new(0, 0, source.len() as u32))
    );
}

#[test]
fn mapped_subtree_maps_reordered_tokens() {
    let MappedSubtree { subtree, token_map } = parse("a b");
    let mut token_trees = subtree.token_trees.clone();
    token_trees.reverse();
    let (text, ranges) =
        MappedSubtree::new(Subtree::new(None, token_trees), token_map).to_mapped_text();
    assert_eq!(text, "b a ");
    assert_eq!(
        ranges,
        RangeMap::new(vec![
            MappedTextRange::new(2, 0, 1),
            MappedTextRange::new(0, 2, 2)
        ])
    );
}
