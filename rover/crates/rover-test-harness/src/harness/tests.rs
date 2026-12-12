use rover_base::colors::RsColor;
use rover_base::text::{TextRange, TextSize};
use rover_ide::framework::{Annotation, HighlightSeverity, StructureViewElement};

use super::completion::with_cfg_attr;
use super::*;
use crate::golden::{GoldenDir, dirs};
use crate::hooks::{HighlightRequest, ResolveOutcome, ResolvedElement, UnwiredEngine};
use crate::util::expect_panic;

#[test]
fn cfg_attr_wraps_attribute_with_caret() {
    assert_eq!(
        with_cfg_attr("#[allow(x)]\n#![allo/*caret*/]\nfn foo() {}"),
        "#[allow(x)]\n#![cfg_attr(unix, allo/*caret*/)]\nfn foo() {}"
    );
    assert_eq!(
        with_cfg_attr("#[der/*caret*/]"),
        "#[cfg_attr(unix, der/*caret*/)]"
    );
}

#[test]
fn parsing_and_lexing_bases() {
    RsParsingTestBase::new("complete").check_tree(
            "struct S;",
            "FILE\n  RsStructItemImpl(STRUCT_ITEM)\n    PsiElement(struct)('struct')\n    PsiWhiteSpace(' ')\n    PsiElement(identifier)('S')\n    PsiElement(;)(';')",
        );
    RsLexerTestBase::default().check_tokens("a", "identifier ('a')");
    if GoldenDir::new(dirs::PARSER_COMPLETE).exists() {
        RsParsingTestBase::new("complete").do_complete_test("test fn");
        RsParsingTestBase::new("partial").do_partial_test("test fn");
        RsLexerTestBase::default().do_test("test comments");
    }
}

#[test]
fn unwired_engine_bases_fail_with_hook_errors() {
    let payload = std::panic::catch_unwind(|| {
        RsResolveTestBase::new()
            .base
            .run_with_hooks(std::sync::Arc::new(UnwiredEngine), |_| {});
        RsResolveTestBase::new()
            .check_by_code("fn foo() {}\n //X\nfn main() { foo(); }\n            //^\n")
    })
    .unwrap_err();
    assert_eq!(
        payload.downcast_ref::<crate::hooks::HookError>(),
        Some(&crate::hooks::HookError::Unwired("resolve_at"))
    );
}

/// A toy engine: names resolve to the function, struct or binding declaring them,
/// integer literals have type `i32`, identifiers named `bad` are errors fixed by renaming.
struct FakeEngine;

use rover_base::ids::FileId;
use rover_db::RoverDb;
use rover_ide::framework::Editor;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::ptr::NodeKey;
use rover_syntax::red::{SyntaxNode, SyntaxToken};

const DECLARATIONS: [SyntaxKind; 3] = [
    SyntaxKind::FUNCTION,
    SyntaxKind::STRUCT_ITEM,
    SyntaxKind::PAT_BINDING,
];

fn token(db: &RoverDb, file: FileId, offset: TextSize) -> Option<SyntaxToken> {
    db.rust_syntax(file)?.token_at_offset(offset).right_biased()
}

fn declaration_name(node: &SyntaxNode) -> Option<String> {
    node.children_with_tokens()
        .filter_map(|it| it.into_token())
        .find(|it| it.kind() == SyntaxKind::IDENTIFIER.raw())
        .map(|it| it.text().to_owned())
}

fn is_declaration(node: &SyntaxNode) -> bool {
    DECLARATIONS.iter().any(|it| it.raw() == node.kind())
}

impl crate::hooks::TestEngineHooks for FakeEngine {
    fn resolve_at(
        &self,
        db: &RoverDb,
        file: FileId,
        offset: TextSize,
        _follow_macro_expansions: bool,
    ) -> crate::hooks::HookResult<ResolveOutcome> {
        let Some(token) =
            token(db, file, offset).filter(|it| it.kind() == SyntaxKind::IDENTIFIER.raw())
        else {
            return Ok(ResolveOutcome::NoReference);
        };
        let root = db.rust_syntax(file).unwrap();
        let target = root
            .descendants()
            .filter(is_declaration)
            .find(|it| declaration_name(it).as_deref() == Some(token.text()));
        Ok(match target {
            Some(node) => ResolveOutcome::Resolved(ResolvedElement {
                key: Some(node.node_key()),
                file: db.file_path(file).unwrap(),
                package: None,
                text: node.text(),
            }),
            None => ResolveOutcome::Unresolved,
        })
    }

    fn named_element_at(
        &self,
        db: &RoverDb,
        file: FileId,
        offset: TextSize,
        _follow_macro_expansions: bool,
    ) -> crate::hooks::HookResult<Option<NodeKey>> {
        Ok(token(db, file, offset)
            .and_then(|it| it.parent_ancestors().find(is_declaration))
            .map(|it| it.node_key()))
    }

    fn expr_type_at(
        &self,
        db: &RoverDb,
        file: FileId,
        offset: TextSize,
        _follow_macro_expansions: bool,
    ) -> crate::hooks::HookResult<Option<String>> {
        Ok(token(db, file, offset)
            .filter(|it| it.kind() == SyntaxKind::INTEGER_LITERAL.raw())
            .map(|_| "i32".to_owned()))
    }

    fn inference_errors(
        &self,
        _db: &RoverDb,
        _file: FileId,
    ) -> crate::hooks::HookResult<Vec<String>> {
        Ok(Vec::new())
    }

    fn untypified_expressions(
        &self,
        _db: &RoverDb,
        _file: FileId,
    ) -> crate::hooks::HookResult<Vec<String>> {
        Ok(Vec::new())
    }

    fn highlight(
        &self,
        db: &RoverDb,
        file: FileId,
        _request: &HighlightRequest,
    ) -> crate::hooks::HookResult<Vec<Annotation>> {
        let root = db.rust_syntax(file).unwrap();
        Ok(root
            .descendants_with_tokens()
            .filter_map(|it| it.into_token())
            .filter(|it| it.text() == "bad")
            .map(|it| {
                Annotation::new(
                    it.text_range(),
                    HighlightSeverity::Error,
                    Some("Bad name".to_owned()),
                )
            })
            .collect())
    }

    fn available_intentions(
        &self,
        _db: &RoverDb,
        editor: &Editor,
        _request: &HighlightRequest,
    ) -> crate::hooks::HookResult<Vec<String>> {
        let caret = usize::from(editor.caret_offset());
        let around = &editor.text()[caret.saturating_sub(3)..(caret + 3).min(editor.text().len())];
        Ok(if around.contains("bad") {
            vec!["Rename to good".to_owned()]
        } else {
            Vec::new()
        })
    }

    fn apply_intention(
        &self,
        _db: &RoverDb,
        editor: &mut Editor,
        _request: &HighlightRequest,
        _name: &str,
    ) -> crate::hooks::HookResult<Option<String>> {
        let start = editor.text().find("bad").unwrap();
        let range = TextRange::at(TextSize::from(start as u32), TextSize::from(3));
        editor.replace_string(range, "good").unwrap();
        Ok(None)
    }
}

fn fake() -> std::sync::Arc<dyn crate::hooks::TestEngineHooks> {
    std::sync::Arc::new(FakeEngine)
}

#[test]
fn resolve_base_with_engine() {
    let base = RsResolveTestBase::new().hooks(fake());
    base.check_by_code(
        r#"
            fn foo() {}
             //X
            fn main() {
                foo();
              //^
            }
        "#,
    );
    base.check_by_code(
        "fn main() {
    nope();
  //^ unresolved
}
",
    );
    let message = expect_panic(|| {
        base.check_by_code(
            "fn foo() {}
fn bar() {}
 //X
fn main() {
    foo();
  //^
}
",
        )
    });
    assert!(
        message.starts_with("reference should resolve to"),
        "{message}"
    );
    base.stub_only_resolve(
        r#"
        //- main.rs
            mod foo;
            fn main() {
                bar();
              //^ main.rs
            }
            fn bar() {}
        //- foo.rs
            pub fn baz() {}
        "#,
    );
    let message = expect_panic(|| {
        base.stub_only_resolve(
            "//- main.rs
fn main() {
    bar();
  //^ foo.rs
}
fn bar() {}
//- foo.rs
",
        )
    });
    assert!(message.starts_with("Should resolve to"), "{message}");
}

#[test]
fn typification_base_with_engine() {
    let base = RsTypificationTestBase::new().hooks(fake());
    base.test_expr(
        "fn main() {
    let x = 92;
          //^ i32
}
",
    );
    base.test_expr(
        "fn main() {
    let x = 92;
          //^ u8 | i32
}
",
    );
    let message = expect_panic(|| {
        base.test_expr(
            "fn main() {
    let x = 92;
          //^ u8
}
",
        )
    });
    assert!(
        message.starts_with("Type mismatch. Expected one of [\"u8\"], found: i32"),
        "{message}"
    );
}

#[test]
fn annotation_base_with_engine() {
    let base = RsAnnotationTestBase::with_inspection("RsBadNameInspection").hooks(fake());
    base.check_errors(r#"fn <error descr="Bad name">bad</error>() {}"#);
    base.check_errors(r#"fn /*error descr="Bad name"*/bad/*error**/() {}"#);
    base.check_errors("fn <error>bad</error>() {}");
    let message = expect_panic(|| base.check_errors("fn bad() {}"));
    assert!(message.starts_with("highlighting differs"), "{message}");
    base.check_fix_by_text(
        "Rename to good",
        r#"fn <error descr="Bad name">b/*caret*/ad</error>() {}"#,
        "fn good() {}",
    );
    base.check_fix_is_unavailable("Rename to good", "fn /*caret*/ok() {}");
}

#[test]
fn annotation_markers() {
    let annotation = Annotation::new(
        TextRange::new(TextSize::from(1), TextSize::from(2)),
        HighlightSeverity::Error,
        Some("E".to_owned()),
    );
    assert_eq!(annotation_to_marker(&annotation).tag, "error");
    let mut colored = Annotation::new(
        TextRange::new(TextSize::from(1), TextSize::from(2)),
        HighlightSeverity::Information,
        None,
    );
    colored.text_attributes = Some(RsColor::Function);
    assert_eq!(annotation_to_marker(&colored).tag, "FUNCTION");
}

#[test]
fn line_marker_expectations() {
    let text = "fn a() {} // - Run,Debug\nfn b() {}\nfn c() {} // - Impl\n";
    assert_eq!(
        expected_line_markers(text, "//"),
        vec![
            (0, "Debug".to_owned()),
            (0, "Run".to_owned()),
            (2, "Impl".to_owned())
        ]
    );
}

#[test]
fn structure_print() {
    let leaf = |name: &str, children| StructureViewElement {
        presentable_text: name.to_owned(),
        location_string: None,
        icon: None,
        range: TextRange::empty(TextSize::from(0)),
        navigation_offset: TextSize::from(0),
        is_public: false,
        children,
    };
    let tree = vec![
        leaf("S", vec![leaf("f: i32", Vec::new())]),
        leaf("main()", Vec::new()),
    ];
    assert_eq!(
        print_structure("main.rs", &tree),
        "-main.rs\n -S\n  -f: i32\n -main()\n"
    );
}

#[test]
fn warning_flags_are_checked() {
    let message = expect_panic(|| {
        RsAnnotationTestBase::with_inspection("RsX").check_errors("<warning>a</warning>")
    });
    assert_eq!(message, "Use `checkWarn = true`");
}
