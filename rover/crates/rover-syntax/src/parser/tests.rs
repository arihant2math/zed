use std::path::{Path, PathBuf};

use super::*;
use crate::doc_syntax::RsDocCommentElementType;
use crate::parser::rust_parser_util::{
    collapsed_token_type, has_proper_token_tree_brace_balance, is_special_macro,
};
use crate::parser::util::{UtilMarkerExt, UtilPsiBuilderExt};
use crate::red::WalkEvent;
use crate::token_type::RS_DOC_COMMENTS;

fn kind(raw: RawSyntaxKind) -> SyntaxKind {
    SyntaxKind::from_raw(raw).expect("invariant: Rust trees only contain Rust kinds")
}

fn psi_class_name(kind: SyntaxKind) -> String {
    let name = match kind {
        DOC_SHORT_REFERENCE_LINK => "DOC_LINK_REFERENCE_SHORT".to_owned(),
        DOC_FULL_REFERENCE_LINK => "DOC_LINK_REFERENCE_FULL".to_owned(),
        _ => format!("{kind:?}"),
    };
    let camel: String = name
        .split('_')
        .map(|part| match part {
            "TT" => "TT".to_owned(),
            _ => {
                let mut chars = part.chars();
                chars.next().map_or_else(String::new, |first| {
                    first.to_string() + &chars.as_str().to_ascii_lowercase()
                })
            }
        })
        .collect();
    format!("Rs{camel}Impl")
}

fn escape(text: &str) -> String {
    text.replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('\t', "\\t")
}

/// Dumps a tree in the format of IntelliJ's `DebugUtil.psiToString`, with doc comments
/// expanded into their Markdown trees.
fn psi_dump(root: &SyntaxNode) -> String {
    let mut out = String::new();
    dump_node(root, 0, &mut out);
    out
}

fn dump_node(root: &SyntaxNode, base: usize, out: &mut String) {
    let mut depth = base;
    let mut empty = Vec::new();
    for event in root.preorder_with_tokens() {
        match event {
            WalkEvent::Enter(element) => {
                if let Some(last) = empty.last_mut() {
                    *last = false;
                }
                let indent = "  ".repeat(depth);
                let k = kind(element.kind());
                match &element {
                    SyntaxElement::Node(node) => {
                        let line = if node.is_root() && base == 0 {
                            "FILE".to_owned()
                        } else if k == ERROR {
                            format!(
                                "PsiErrorElement:{}",
                                node.error_message().unwrap_or_default()
                            )
                        } else if k == DUMMY_BLOCK {
                            "PsiElement(DUMMY_BLOCK)".to_owned()
                        } else {
                            format!("{}({})", psi_class_name(k), k.debug_name())
                        };
                        if !(node.is_root() && base > 0) {
                            out.push_str(&format!("{indent}{line}\n"));
                            depth += 1;
                            empty.push(true);
                        }
                    }
                    SyntaxElement::Token(token) => {
                        let text = escape(token.text());
                        if RS_DOC_COMMENTS.contains(k.raw()) {
                            out.push_str(&format!("{indent}PsiComment({})\n", k.debug_name()));
                            let doc = RsDocCommentElementType::do_parse_contents(
                                k,
                                token.text(),
                                &parse_doc_link_path,
                            )
                            .expect("invariant: a doc comment kind");
                            dump_node(&SyntaxNode::new_detached(doc), depth + 1, out);
                            continue;
                        }
                        let line = if k == WHITE_SPACE {
                            format!("PsiWhiteSpace('{text}')")
                        } else if RS_COMMENTS.contains(k.raw()) {
                            format!("PsiComment({})('{text}')", k.debug_name())
                        } else {
                            format!("PsiElement({})('{text}')", k.debug_name())
                        };
                        out.push_str(&format!("{indent}{line}\n"));
                    }
                }
            }
            WalkEvent::Leave(SyntaxElement::Node(node)) => {
                if node.is_root() && base > 0 {
                    continue;
                }
                if empty.pop() == Some(true) {
                    out.push_str(&format!("{}<empty list>\n", "  ".repeat(depth)));
                }
                depth -= 1;
            }
            WalkEvent::Leave(SyntaxElement::Token(_)) => {}
        }
    }
}

fn file(text: &str) -> Parse<RsFile> {
    parse_file(text, FileId(0))
}

fn errors(text: &str) -> Vec<String> {
    file(text)
        .syntax_errors()
        .iter()
        .map(|error| error.message.clone())
        .collect()
}

fn assert_no_errors(text: &str) -> Parse<RsFile> {
    let parse = file(text);
    assert!(
        parse.syntax_errors().is_empty(),
        "unexpected errors {:?} in\n{}",
        parse.syntax_errors(),
        psi_dump(&parse.syntax_node())
    );
    parse
}

fn kinds(node: &SyntaxNode) -> Vec<SyntaxKind> {
    node.descendants().map(|node| kind(node.kind())).collect()
}

fn has_kind(node: &SyntaxNode, expected: SyntaxKind) -> bool {
    node.descendants().any(|node| node.kind() == expected.raw())
}

fn count_kind(node: &SyntaxNode, expected: SyntaxKind) -> usize {
    node.descendants()
        .filter(|node| node.kind() == expected.raw())
        .count()
}

fn token_kinds(node: &SyntaxNode) -> Vec<(SyntaxKind, String)> {
    node.descendants_with_tokens()
        .filter_map(|element| element.into_token())
        .filter(|token| token.kind() != WHITE_SPACE.raw())
        .map(|token| (kind(token.kind()), token.text().to_owned()))
        .collect()
}

fn check_dump(text: &str, expected: &str) {
    let actual = psi_dump(&file(text).syntax_node());
    assert_eq!(actual.trim_end(), expected.trim(), "actual:\n{actual}");
}

fn intellij_fixtures() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    let path = Path::new(&home)
        .join("src/intellij-rust/src/test/resources/org/rust/lang/core/parser/fixtures");
    path.is_dir().then_some(path)
}

/// Fixtures of intellij-rust's `RsCompleteParsingTestCase` and `RsPartialParsingTestCase`.
/// `trait_aliases` is not part of the test cases and is out of date.
#[test]
fn intellij_parsing_fixtures() {
    let Some(base) = intellij_fixtures() else {
        eprintln!("intellij-rust parser fixtures not found, skipping");
        return;
    };
    let mut failed = Vec::new();
    let mut count = 0;
    for dir in ["complete", "partial"] {
        let mut entries: Vec<PathBuf> = std::fs::read_dir(base.join(dir))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "rs"))
            .collect();
        entries.sort();
        for path in entries {
            let name = path.file_stem().unwrap().to_str().unwrap().to_owned();
            let text = std::fs::read_to_string(&path).unwrap();
            let parse = file(text.trim());
            let Ok(expected) = std::fs::read_to_string(path.with_extension("txt")) else {
                // `way_too_many_type_quals` only checks that parsing terminates.
                continue;
            };
            if name == "trait_aliases" {
                continue;
            }
            count += 1;
            // `block_cast_expr` is the complete fixture of `RsCompleteParsingErrorTestCase`.
            let has_errors = !parse.syntax_errors().is_empty();
            if has_errors != (dir == "partial" || name == "block_cast_expr") {
                failed.push(format!("{dir}/{name}: has errors = {has_errors}"));
            }
            let actual = psi_dump(&parse.syntax_node());
            if actual.trim_end() != expected.replace("\r\n", "\n").trim_end() {
                failed.push(format!("{dir}/{name}: tree differs"));
            }
        }
    }
    assert!(count > 90);
    assert!(failed.is_empty(), "{failed:#?}");
}

#[test]
fn simple_function() {
    check_dump(
        "fn main() {}",
        r#"
FILE
  RsFunctionImpl(FUNCTION)
    PsiElement(fn)('fn')
    PsiWhiteSpace(' ')
    PsiElement(identifier)('main')
    RsValueParameterListImpl(VALUE_PARAMETER_LIST)
      PsiElement(()('(')
      PsiElement())(')')
    PsiWhiteSpace(' ')
    RsBlockImpl(BLOCK)
      PsiElement({)('{')
      PsiElement(})('}')
"#,
    );
}

#[test]
fn parse_is_lossless() {
    let text = "#!/usr/bin/env run\n//! docs\n#![allow(x)]\n/* c */ fn f<'a, T: 'a>(x: &'a T) -> T where T: Clone { x.clone() }\n";
    let parse = file(text);
    assert_eq!(parse.syntax_node().text(), text);
    assert_eq!(parse.tree().syntax().kind(), FILE.raw());
    assert!(parse.tree().shebang_line().is_some());
    assert_eq!(parse.tree().inner_attr_list().count(), 1);
    assert!(parse.syntax_errors().is_empty());
    assert_eq!(parse.origin(), &TreeOrigin::Physical(FileId(0)));
    let broken = "fn ) { struct \u{1F600} ;; }}} impl";
    assert_eq!(file(broken).syntax_node().text(), broken);
}

#[test]
fn inner_attributes_in_match_body() {
    let parse = assert_no_errors(
        "fn f(x: u8) -> u8 { match x { #![allow(unreachable_patterns)] #[cfg(unix)] 0 => 1, _ => 2 } }",
    );
    let body = parse
        .syntax_node()
        .descendants()
        .find(|node| node.kind() == MATCH_BODY.raw())
        .unwrap();
    let children: Vec<_> = body.children().map(|node| kind(node.kind())).collect();
    assert_eq!(children, [INNER_ATTR, MATCH_ARM, MATCH_ARM]);
    assert_eq!(count_kind(&body, OUTER_ATTR), 1);
}

#[test]
fn edition_2015_constructs() {
    let parse = assert_no_errors(
        r#"
extern crate foo;
extern crate bar as baz;
use foo::{self, bar::*, baz as qux};
trait T { fn anon(u8, &str); fn f(&self) -> Box<Fn(u8) -> u8>; }
fn ranges() { match 1 { 0...9 => {} _ => {} } }
fn dyn_as_ident() { let dyn = 1; let async = 2; let try = 3; }
fn main() { try!(foo()); }
"#,
    );
    let root = parse.syntax_node();
    assert_eq!(count_kind(&root, EXTERN_CRATE_ITEM), 2);
    assert!(has_kind(&root, USE_GROUP));
    assert!(has_kind(&root, PAT_RANGE));
    assert!(has_kind(&root, MACRO_CALL));
    // In expression position `dyn`, `async` and `try` stay identifiers.
    assert!(
        !token_kinds(&root)
            .iter()
            .any(|(k, _)| matches!(k, DYN | ASYNC | TRY))
    );
}

#[test]
fn edition_2018_constructs() {
    let parse = assert_no_errors(
        r#"
use crate::a::b;
pub(crate) async fn f() -> Result<(), Box<dyn std::error::Error + Send>> {
    let x = async move { 1 }.await;
    let y = try { 1 };
    let r#type = 1;
    let z = foo()?;
    Ok(())
}
pub(in crate::a) struct S;
fn g(x: impl Iterator<Item = u8>) -> impl Fn() {}
"#,
    );
    let root = parse.syntax_node();
    let tokens = token_kinds(&root);
    assert!(tokens.contains(&(ASYNC, "async".to_owned())));
    assert!(tokens.contains(&(DYN, "dyn".to_owned())));
    assert!(tokens.contains(&(TRY, "try".to_owned())));
    assert!(has_kind(&root, TRY_EXPR));
    assert!(has_kind(&root, VIS_RESTRICTION));
    assert!(has_kind(&root, ASSOC_TYPE_BINDING));
    assert!(has_kind(&root, TRAIT_TYPE));
    assert!(has_kind(&root, BLOCK_EXPR));
}

#[test]
fn edition_2021_constructs() {
    let parse = assert_no_errors(
        r#"
fn f<const N: usize, T: ?Sized>(a: [u8; N]) where [(); N]: {
    let closure = |x: i32| -> i32 { x + 1 };
    let s = format!("{a} {b:?}", b = 1);
    let [first, .., last] = a;
    let v = vec![0; N];
    if let Some(x) = opt && x > 0 {}
    let x @ 1..=5 = 3 else { return };
    let S { a, .. } = s;
    for (i, x) in v.iter().enumerate() {}
    'outer: loop { break 'outer; }
    let t = t.0.1;
    unsafe { core::arch::asm!("nop", options(nostack)); }
}
"#,
    );
    let root = parse.syntax_node();
    assert!(has_kind(&root, CONST_PARAMETER));
    assert!(has_kind(&root, LAMBDA_EXPR));
    assert!(has_kind(&root, FORMAT_MACRO_ARGUMENT));
    assert!(has_kind(&root, VEC_MACRO_ARGUMENT));
    assert!(has_kind(&root, LET_EXPR));
    assert!(has_kind(&root, LET_ELSE_BRANCH));
    assert!(has_kind(&root, PAT_REST));
    assert!(has_kind(&root, LABEL_DECL));
    assert!(has_kind(&root, ASM_MACRO_ARGUMENT));
}

#[test]
fn edition_2024_constructs() {
    let parse = assert_no_errors(
        r#"
unsafe extern "C" {
    pub fn sqrt(x: f64) -> f64;
    pub static PTR: *const u8;
}
fn f() -> impl Iterator<Item = u8> + '_ {
    let c = async || {};
    let gen = 1;
    let r = &raw const x;
    let m = &raw mut y;
}
#[unsafe(no_mangle)]
pub extern "C" fn g() {}
"#,
    );
    let root = parse.syntax_node();
    assert!(has_kind(&root, FOREIGN_MOD_ITEM));
    assert!(token_kinds(&root).contains(&(RAW, "raw".to_owned())));
    assert_eq!(count_kind(&root, UNARY_EXPR), 2);
}

#[test]
fn unsafe_attributes() {
    check_dump(
        "#![unsafe(no_mangle)]\n#[unsafe(export_name = \"foo\")]\nfn f() {}",
        r#"
FILE
  RsInnerAttrImpl(INNER_ATTR)
    PsiElement(#)('#')
    PsiElement(!)('!')
    PsiElement([)('[')
    PsiElement(unsafe)('unsafe')
    PsiElement(()('(')
    RsMetaItemImpl(META_ITEM)
      RsPathImpl(PATH)
        PsiElement(identifier)('no_mangle')
    PsiElement())(')')
    PsiElement(])(']')
  PsiWhiteSpace('\n')
  RsFunctionImpl(FUNCTION)
    RsOuterAttrImpl(OUTER_ATTR)
      PsiElement(#)('#')
      PsiElement([)('[')
      PsiElement(unsafe)('unsafe')
      PsiElement(()('(')
      RsMetaItemImpl(META_ITEM)
        RsPathImpl(PATH)
          PsiElement(identifier)('export_name')
        PsiWhiteSpace(' ')
        PsiElement(=)('=')
        PsiWhiteSpace(' ')
        RsLitExprImpl(LIT_EXPR)
          PsiElement(STRING_LITERAL)('"foo"')
      PsiElement())(')')
      PsiElement(])(']')
    PsiWhiteSpace('\n')
    PsiElement(fn)('fn')
    PsiWhiteSpace(' ')
    PsiElement(identifier)('f')
    RsValueParameterListImpl(VALUE_PARAMETER_LIST)
      PsiElement(()('(')
      PsiElement())(')')
    PsiWhiteSpace(' ')
    RsBlockImpl(BLOCK)
      PsiElement({)('{')
      PsiElement(})('}')
"#,
    );

    let parse = assert_no_errors(
        r#"
#[unsafe(link_section = ".text")]
static S: u32 = 1;
#[cfg_attr(unix, unsafe(no_mangle), inline)]
fn g() {}
#[unsafe(no_mangle x)]
fn h() {}
"#,
    );
    let root = parse.syntax_node();
    assert!(has_kind(&root, COMPACT_TT));
    assert_eq!(count_kind(&root, META_ITEM), 6);
}

#[test]
fn items() {
    let parse = assert_no_errors(
        r#"
mod a { pub mod b; }
union U { a: u32, b: f32 }
pub default fn spec() {}
auto trait Send {}
unsafe impl<T> Sync for S<T> {}
impl<T> Default for S<T> { default fn default() -> Self { S } type A = u8; const C: u8 = 1; }
enum E { A, B(u8), C { x: u8 } = 3 }
type Alias<T> = Vec<T>;
static mut X: u8 = 0;
const _: () = ();
macro_rules! m { ($x:expr) => { $x }; () => {} }
macro m2($x:expr) { $x }
trait Tr: Copy where Self: Sized { type A: Clone; fn f(); }
trait Alias2 = Tr + Send;
extern "C" { fn ext(x: i32, ...); }
"#,
    );
    let root = parse.syntax_node();
    for expected in [
        MOD_ITEM,
        MOD_DECL_ITEM,
        STRUCT_ITEM,
        FUNCTION,
        TRAIT_ITEM,
        IMPL_ITEM,
        ENUM_ITEM,
        TYPE_ALIAS,
        CONSTANT,
        MACRO,
        MACRO_2,
        TRAIT_ALIAS,
        FOREIGN_MOD_ITEM,
        VARIADIC,
    ] {
        assert!(has_kind(&root, expected), "{expected:?}");
    }
    let tokens = token_kinds(&root);
    for contextual in [UNION, DEFAULT, AUTO] {
        assert!(
            tokens.iter().any(|(k, _)| *k == contextual),
            "{contextual:?}"
        );
    }
}

#[test]
fn contextual_keywords_stay_identifiers_elsewhere() {
    let parse = assert_no_errors(
        "fn f() { let union = 1; union; default(); auto::x(); let raw = 2; raw; dyn!(); macro_rules(); }",
    );
    let tokens = token_kinds(&parse.syntax_node());
    assert!(
        !tokens
            .iter()
            .any(|(k, _)| matches!(k, UNION | DEFAULT | AUTO | RAW | DYN))
    );
}

#[test]
fn composite_operators() {
    let parse = assert_no_errors(
        "fn f() { a >>= 1; b <<= 2; c = a >> b << c; d = a >= b && c <= d || e; let x: Vec<Vec<u8>>= v; }",
    );
    let root = parse.syntax_node();
    let ops: Vec<SyntaxKind> = root
        .descendants()
        .filter(|node| node.kind() == BINARY_OP.raw())
        .map(|node| kind(node.first_token().unwrap().kind()))
        .collect();
    assert_eq!(
        ops,
        [GTGTEQ, LTLTEQ, EQ, GTGT, LTLT, EQ, GTEQ, ANDAND, LTEQ, OROR]
    );
    // `>>=` after nested generics is two closing angles and `=`
    let let_decl = root
        .descendants()
        .find(|node| node.kind() == LET_DECL.raw())
        .unwrap();
    assert!(has_kind(&let_decl, PATH_TYPE));
    assert!(!token_kinds(&let_decl).iter().any(|(k, _)| *k == GTGTEQ));
}

#[test]
fn composite_operators_require_adjacent_tokens() {
    let parse = file("fn f() { a > > b; }");
    assert!(!parse.syntax_errors().is_empty());
    assert!(
        !token_kinds(&parse.syntax_node())
            .iter()
            .any(|(k, _)| *k == GTGT)
    );
}

#[test]
fn range_operators() {
    let parse = assert_no_errors(
        "fn f() { let a = 0..10; let b = ..=5; let c = ..; let d = 1..; match x { 0..=9 => {} 10... => {} _ => {} } }",
    );
    let root = parse.syntax_node();
    assert_eq!(count_kind(&root, RANGE_EXPR), 4);
    assert_eq!(count_kind(&root, PAT_RANGE), 2);
}

#[test]
fn float_literals() {
    let parse = assert_no_errors("fn f() { 1.0; 2.; 1e3; 3e-4; 1f32; 0x1f; t.0.1; 1.foo(); }");
    let tokens = token_kinds(&parse.syntax_node());
    let floats: Vec<&str> = tokens
        .iter()
        .filter(|(k, _)| *k == FLOAT_LITERAL)
        .map(|(_, text)| text.as_str())
        .collect();
    assert_eq!(floats, ["1.0", "2.", "1e3", "3e-4", "1f32"]);
    let integers: Vec<&str> = tokens
        .iter()
        .filter(|(k, _)| *k == INTEGER_LITERAL)
        .map(|(_, text)| text.as_str())
        .collect();
    assert_eq!(integers, ["0x1f", "0", "1", "1"]);
}

#[test]
fn struct_literals_are_restricted_in_conditions() {
    let parse =
        assert_no_errors("fn f() { if x == S {} else {} while a {} match s { _ => S { a: 1 } } }");
    let root = parse.syntax_node();
    assert_eq!(count_kind(&root, STRUCT_LITERAL), 1);
    assert!(has_kind(&root, IF_EXPR) && has_kind(&root, ELSE_BRANCH));
}

#[test]
fn statement_mode_block_expressions() {
    let parse = assert_no_errors("fn f() { {1} & x; let _ = {1} & x; }");
    let root = parse.syntax_node();
    assert_eq!(count_kind(&root, BINARY_EXPR), 1);
    assert_eq!(count_kind(&root, UNARY_EXPR), 1);
}

#[test]
fn special_macros() {
    let parse = assert_no_errors(
        r#"
fn f() {
    println!("{}", 1);
    write!(f, "x")?;
    assert_eq!(a, b, "msg {}", c);
    dbg!(x);
    let v = vec![1, 2, 3];
    include_str!("a.txt");
    concat!("a", 1);
    env!("PATH");
    asm!("mov {0}, {1}", out(reg) x, in(reg) y);
    foo!(anything at all ; ;);
}
include!("generated.rs");
"#,
    );
    let root = parse.syntax_node();
    assert_eq!(count_kind(&root, FORMAT_MACRO_ARGUMENT), 2);
    assert_eq!(count_kind(&root, ASSERT_MACRO_ARGUMENT), 1);
    assert_eq!(count_kind(&root, EXPR_MACRO_ARGUMENT), 1);
    assert_eq!(count_kind(&root, VEC_MACRO_ARGUMENT), 1);
    assert_eq!(count_kind(&root, INCLUDE_MACRO_ARGUMENT), 2);
    assert_eq!(count_kind(&root, CONCAT_MACRO_ARGUMENT), 1);
    assert_eq!(count_kind(&root, ENV_MACRO_ARGUMENT), 1);
    assert_eq!(count_kind(&root, ASM_MACRO_ARGUMENT), 1);
    assert_eq!(count_kind(&root, MACRO_ARGUMENT), 1);
    assert!(is_special_macro("format_args"));
    assert!(is_special_macro("include"));
    assert!(!is_special_macro("foo"));
}

#[test]
fn special_expression_macros_are_not_block_macro_statements() {
    // Block macro statements forbid special expression macros, so `vec! {}` is parsed as an
    // expression statement, and `foo! {}` as a macro statement.
    let parse = assert_no_errors("fn f() { vec! { 1, 2 } foo! { 1, 2 } }");
    let root = parse.syntax_node();
    let vec_call = root
        .descendants()
        .find(|node| node.kind() == VEC_MACRO_ARGUMENT.raw())
        .and_then(|node| node.parent())
        .unwrap();
    assert_eq!(vec_call.parent().unwrap().kind(), MACRO_EXPR.raw());
    let foo_call = root
        .descendants()
        .find(|node| node.kind() == MACRO_ARGUMENT.raw())
        .and_then(|node| node.parent())
        .unwrap();
    assert_eq!(foo_call.parent().unwrap().kind(), BLOCK.raw());
}

#[test]
fn macro_calls_need_semicolons() {
    assert_eq!(errors("foo!(x)\nfn f() {}"), ["`;` expected, got 'fn'"]);
    assert!(errors("foo! { x }\nfn f() {}").is_empty());
    assert_eq!(
        errors("format!(\"{}\")\nfn f() {}"),
        ["`;` expected, got 'fn'"]
    );
    assert_eq!(errors("foo! x y")[0], "<macro argument> expected, got 'y'");
    assert_eq!(errors("foo! x"), ["<macro argument> expected, got ''"]);
}

#[test]
fn macro_rules_bodies_are_lazy() {
    let parse = file("macro_rules! m { ($($x:expr),* $(,)?) => { vec![$($x),*] }; }");
    let root = parse.syntax_node();
    let body = root
        .children()
        .find(|node| node.kind() == MACRO.raw())
        .and_then(|node| node.children().find(|node| node.kind() == MACRO_BODY.raw()))
        .unwrap();
    assert!(body.green().is_unparsed_lazy());
    let kinds = kinds(&body);
    assert!(!body.green().is_unparsed_lazy());
    assert!(parse.syntax_errors().is_empty());
    for expected in [
        MACRO_CASE,
        MACRO_PATTERN,
        MACRO_BINDING_GROUP,
        MACRO_BINDING,
        MACRO_EXPANSION,
    ] {
        assert!(kinds.contains(&expected), "{expected:?}");
    }
}

#[test]
fn function_bodies_are_lazy() {
    let parse = file("fn f() { let x = 1 + ; }\nfn g() { if true {} }");
    let root = parse.syntax_node();
    let blocks: Vec<SyntaxNode> = root
        .children()
        .filter(|node| node.kind() == FUNCTION.raw())
        .filter_map(|function| function.children().find(|node| node.kind() == BLOCK.raw()))
        .collect();
    assert_eq!(blocks.len(), 2);
    assert!(blocks.iter().all(|block| block.green().is_unparsed_lazy()));
    assert_eq!(parse.syntax_errors().len(), 1);
    assert!(blocks.iter().all(|block| !block.green().is_unparsed_lazy()));
    // The error is placed before the whitespace preceding `;`.
    assert_eq!(
        parse.syntax_errors()[0].range,
        TextRange::empty(TextSize::new(20))
    );
    // Non function blocks are parsed eagerly.
    let if_block = blocks[1]
        .descendants()
        .find(|node| node.kind() == IF_EXPR.raw())
        .and_then(|node| node.children().find(|node| node.kind() == BLOCK.raw()))
        .unwrap();
    assert!(!if_block.green().is_unparsed_lazy());
}

#[test]
fn reparsed_files_reuse_parsed_function_bodies() {
    let function_blocks = |root: &SyntaxNode| -> Vec<SyntaxNode> {
        root.children()
            .filter(|node| node.kind() == FUNCTION.raw())
            .filter_map(|function| function.children().find(|node| node.kind() == BLOCK.raw()))
            .collect()
    };
    let old = file("fn f() { a + b; }\nfn g() { foo!(x); }\nfn h() {}");
    let old_root = old.syntax_node();
    let _ = old.syntax_errors();
    let new_text = "fn f() { a + b; }\nfn g() { foo!(x); }\nfn h() { c }";
    let new = file(new_text);
    let new_root = new.syntax_node();
    new_root.green().reuse_parsed_lazy_nodes(old_root.green());

    let blocks = function_blocks(&new_root);
    let old_blocks = function_blocks(&old_root);
    assert!(!blocks[0].green().is_unparsed_lazy());
    assert!(!blocks[1].green().is_unparsed_lazy());
    assert!(blocks[2].green().is_unparsed_lazy());
    assert_eq!(
        blocks[1].green().children(),
        old_blocks[1].green().children()
    );
    assert_eq!(psi_dump(&new_root), psi_dump(&file(new_text).syntax_node()));
}

#[test]
fn macro_call_arguments_are_lazy() {
    let parse = file("foo!(a, b + c, $x [ { } ]);");
    let argument = parse
        .syntax_node()
        .children()
        .find(|node| node.kind() == MACRO_CALL.raw())
        .and_then(|node| {
            node.children()
                .find(|node| node.kind() == MACRO_ARGUMENT.raw())
        })
        .unwrap();
    assert!(argument.green().is_unparsed_lazy());
    assert_eq!(argument.text(), "(a, b + c, $x [ { } ])");
    assert!(kinds(&argument).contains(&MACRO_ARGUMENT_TT));
    assert!(parse.syntax_errors().is_empty());
}

#[test]
fn adjacent_line_comments_bind_to_items() {
    let text = "// detached\n\n// attached\n/// doc\nfn f() {}\nstruct S {\n    // field comment\n    f: u8,\n}\nenum E {\n    /* block */\n    // variant comment\n    A,\n}";
    let parse = assert_no_errors(text);
    let root = parse.syntax_node();
    let function = root
        .children()
        .find(|node| node.kind() == FUNCTION.raw())
        .unwrap();
    assert!(function.text().starts_with("// attached\n/// doc\nfn"));
    let field = root
        .descendants()
        .find(|node| node.kind() == NAMED_FIELD_DECL.raw())
        .unwrap();
    assert_eq!(field.text(), "// field comment\n    f: u8");
    let variant = root
        .descendants()
        .find(|node| node.kind() == ENUM_VARIANT.raw())
        .unwrap();
    // Block comments do not bind, eol comments do.
    assert_eq!(variant.text(), "// variant comment\n    A");
}

#[test]
fn doc_comments_always_bind() {
    let parse = assert_no_errors("/// doc\n\n// comment\n\nfn f() {}");
    let function = parse
        .syntax_node()
        .children()
        .find(|node| node.kind() == FUNCTION.raw())
        .unwrap();
    assert!(function.text().starts_with("/// doc"));
}

#[test]
fn recovery_after_incomplete_function() {
    let parse = file("fn foo\nstruct Bar { f: f32 }");
    let root = parse.syntax_node();
    assert!(has_kind(&root, FUNCTION));
    let structure = root
        .children()
        .find(|node| node.kind() == STRUCT_ITEM.raw())
        .unwrap();
    assert_eq!(structure.text(), "struct Bar { f: f32 }");
    assert!(has_kind(&structure, NAMED_FIELD_DECL));
    assert_eq!(
        parse
            .syntax_errors()
            .iter()
            .map(|error| error.message.as_str())
            .collect::<Vec<_>>(),
        ["'(' or < expected, got 'struct'"]
    );
}

#[test]
fn recovery_from_unclosed_braces() {
    let text = "fn main() {\n    let x = 1;\n    if x {\n";
    let parse = file(text);
    let root = parse.syntax_node();
    assert!(has_kind(&root, LET_DECL));
    assert!(has_kind(&root, IF_EXPR));
    assert_eq!(
        parse.syntax_errors(),
        [SyntaxError {
            message: "<item> or <statement> expected".to_owned(),
            range: TextRange::empty(TextSize::of(text.trim_end())),
        }]
    );

    let parse = file("struct S {\n    a: u8,\nfn f() {}\n");
    assert!(!parse.syntax_errors().is_empty());
    assert!(has_kind(&parse.syntax_node(), NAMED_FIELD_DECL));
}

#[test]
fn recovery_from_extra_closing_braces() {
    let parse = file("fn f() {}\n}\nfn g() {}");
    let root = parse.syntax_node();
    assert_eq!(count_kind(&root, FUNCTION), 2);
    assert_eq!(parse.syntax_errors().len(), 1);
}

#[test]
fn recovery_inside_items() {
    let parse =
        file("impl S {\n    fn a(&self) -> {}\n    fn b() {}\n}\ntrait T { fn c(; fn d(); }");
    let root = parse.syntax_node();
    assert_eq!(count_kind(&root, FUNCTION), 4);
    assert!(parse.syntax_errors().len() >= 2);
}

#[test]
fn incomplete_paths() {
    let parse = file("use foo::;\nfn f() { foo::; let x: a::<; }");
    let root = parse.syntax_node();
    assert!(has_kind(&root, USE_ITEM));
    assert!(has_kind(&root, PATH));
    assert!(parse.syntax_errors().len() >= 2);

    let fragment = parse_expression_code_fragment("foo::", TreeOrigin::synthetic());
    let path = fragment
        .syntax_node()
        .descendants()
        .find(|node| node.kind() == PATH.raw())
        .unwrap();
    assert_eq!(path.text(), "foo::");
    assert_eq!(fragment.syntax_errors().len(), 1);
    assert_eq!(
        fragment.syntax_errors()[0].message,
        "'!', '::', <, identifier or '{' expected"
    );
}

#[test]
fn ok_reports_errors() {
    assert!(file("fn f() {}").ok().is_ok());
    let errors = file("fn f( {}").ok().unwrap_err();
    assert_eq!(errors.len(), 1);
    assert_eq!(
        errors[0].to_string(),
        format!("{} at {:?}", errors[0].message, errors[0].range)
    );
}

#[test]
fn macro_body() {
    let parse = parse_macro_body("{ ($a:ident) => { $a }; ($($t:tt)*) => ( $($t)* ) }");
    assert!(parse.syntax_errors().is_empty());
    let body = parse.tree();
    assert_eq!(body.macro_case_list().count(), 2);
    assert!(body.lbrace().is_some());
    assert!(!parse.green().is_unparsed_lazy());

    let broken = parse_macro_body("{ ($a:ident) { $a } }");
    assert_eq!(broken.syntax_errors()[0].message, "'=>' expected, got '{'");
    assert_eq!(broken.syntax_node().text(), "{ ($a:ident) { $a } }");

    let not_braced = parse_macro_body("($a) => {}");
    assert_eq!(not_braced.syntax_node().kind(), MACRO_BODY.raw());
    assert!(!not_braced.syntax_errors().is_empty());
}

#[test]
fn macro_argument() {
    let parse = parse_macro_argument("[a, $b, 'c, \"d\", (e { f })]");
    assert!(parse.syntax_errors().is_empty());
    let argument = parse.tree();
    assert!(argument.lit_expr_list().count() == 1);
    assert!(argument.macro_argument_tt_list().count() == 1);
    let kinds = kinds(argument.syntax());
    assert!(kinds.contains(&MACRO_BODY_IDENT));
    assert!(kinds.contains(&MACRO_BODY_QUOTE_IDENT));

    let unbalanced = parse_macro_argument("(a, [b)");
    assert!(!unbalanced.syntax_errors().is_empty());
    assert_eq!(unbalanced.syntax_node().text(), "(a, [b)");
}

#[test]
fn code_fragments() {
    let origin = TreeOrigin::synthetic;

    let expr = parse_expression_code_fragment("a + b * c", origin());
    assert!(expr.syntax_errors().is_empty());
    assert_eq!(
        expr.tree().expr().unwrap().syntax().kind(),
        BINARY_EXPR.raw()
    );

    let empty = parse_expression_code_fragment("", origin());
    assert!(empty.syntax_errors().is_empty());
    assert!(empty.tree().expr().is_none());

    let stmt = parse_statement_code_fragment("let x = 1;", origin());
    assert!(stmt.syntax_errors().is_empty());
    assert!(has_kind(&stmt.syntax_node(), LET_DECL));

    let type_ref = parse_type_reference_code_fragment("&'a mut Vec<dyn Fn(u8) -> u8>", origin());
    assert!(type_ref.syntax_errors().is_empty());
    assert_eq!(
        type_ref.tree().type_reference().unwrap().syntax().kind(),
        REF_LIKE_TYPE.raw()
    );

    let value_path = parse_value_path_code_fragment("Vec::<u8>::new", origin());
    assert!(value_path.syntax_errors().is_empty());
    assert!(has_kind(&value_path.syntax_node(), TYPE_ARGUMENT_LIST));
    // Value paths need `::` before type arguments.
    assert!(
        !parse_value_path_code_fragment("Vec<u8>::new", origin())
            .syntax_errors()
            .is_empty()
    );

    let type_path = parse_type_path_code_fragment("std::Fn(u8) -> u8", origin());
    assert!(type_path.syntax_errors().is_empty());
    assert!(has_kind(&type_path.syntax_node(), RET_TYPE));

    let repl = parse_repl_code_fragment("let x = 1;\nfn f() {}\nx + 1", origin());
    assert!(repl.syntax_errors().is_empty());
    let repl_kinds = kinds(&repl.syntax_node());
    assert!(repl_kinds.contains(&LET_DECL));
    assert!(repl_kinds.contains(&FUNCTION));
    assert!(repl_kinds.contains(&EXPR_STMT));

    let trailing = parse_expression_code_fragment("a b", origin());
    assert!(!trailing.syntax_errors().is_empty());
    assert_eq!(trailing.syntax_node().text(), "a b");
}

#[test]
fn code_fragments_keep_their_origin() {
    let context = file("fn f() { let x = 1; }");
    let let_decl = context
        .syntax_node()
        .descendants()
        .find(|node| node.kind() == LET_DECL.raw())
        .unwrap();
    let origin = TreeOrigin::CodeFragment {
        tree_id: rover_base::ids::TreeId::next_ephemeral(),
        context_tree: let_decl.tree_id(),
        context_ptr: crate::ptr::SyntaxNodePtr::new(&let_decl),
        kind: crate::red::CodeFragmentKind::Expression,
    };
    let fragment = parse_expression_code_fragment("x + 1", origin.clone());
    assert_eq!(fragment.origin(), &origin);
    assert_eq!(fragment.syntax_node().tree_id(), origin.tree_id());
}

#[test]
fn macro_expansions() {
    let origin = TreeOrigin::synthetic;
    let cases = [
        (MacroExpansionContext::Expr, "a + 1", BINARY_EXPR),
        (MacroExpansionContext::Pat, "Some(x)", PAT_TUPLE_STRUCT),
        (MacroExpansionContext::Type, "Vec<u8>", PATH_TYPE),
        (MacroExpansionContext::Stmt, "let x = 1; foo();", LET_DECL),
        (MacroExpansionContext::MetaItemValue, "\"value\"", LIT_EXPR),
        (
            MacroExpansionContext::Item,
            "struct S; fn f() {}",
            STRUCT_ITEM,
        ),
    ];
    for (context, text, expected) in cases {
        let parse = parse_macro_expansion(text, context, origin());
        // The function a pattern is wrapped into has no body.
        let expected_errors = usize::from(context == MacroExpansionContext::Pat);
        assert_eq!(parse.syntax_errors().len(), expected_errors, "{context:?}");
        let root = parse.syntax_node();
        let start = context.expansion_file_start_offset();
        let range = TextRange::at(start, TextSize::of(text));
        assert_eq!(&root.text()[std::ops::Range::<usize>::from(range)], text);
        let node = root
            .descendants()
            .find(|node| node.kind() == expected.raw())
            .unwrap_or_else(|| panic!("{context:?}: no {expected:?}"));
        assert_eq!(node.text_range().start(), start, "{context:?}");
    }
    assert_eq!(
        MacroExpansionContext::Stmt.prepare_expanded_text_for_parsing("x"),
        "fn f(){x}"
    );
}

#[test]
fn doc_link_paths() {
    let path = parse_doc_link_path("std::vec::Vec<T>").unwrap();
    assert_eq!(path.len(), 1);
    assert_eq!(path[0].kind(), PATH.raw());
    let mut text = String::new();
    path[0].write_text(&mut text);
    assert_eq!(text, "std::vec::Vec<T>");
    assert!(parse_doc_link_path("not a path").is_none());
    assert!(parse_doc_link_path("1 + 2").is_none());
}

#[test]
fn space_requirements() {
    let parse = file("//! d\nfn f() { a + b; x.y; } // c\nfn g() {}");
    let root = parse.syntax_node();
    let tokens: Vec<SyntaxElement> = root
        .descendants_with_tokens()
        .filter(|element| element.as_token().is_some())
        .collect();
    let find = |text: &str| {
        tokens
            .iter()
            .find(|element| element.text() == text)
            .unwrap()
            .clone()
    };
    assert_eq!(
        space_existence_type_between_tokens(&find("fn"), &find("f")),
        SpaceRequirements::Must
    );
    assert_eq!(
        space_existence_type_between_tokens(&find("x"), &find(".")),
        SpaceRequirements::May
    );
    assert_eq!(
        space_existence_type_between_tokens(&find("// c"), &find("g")),
        SpaceRequirements::MustLineBreak
    );
    assert_eq!(
        space_existence_type_between_tokens(&find("+"), &find("+")),
        SpaceRequirements::May
    );
    assert_eq!(
        space_existence_type_between_tokens(&find("d"), &find("fn")),
        SpaceRequirements::MustLineBreak
    );
    let doc_comment = root
        .descendants_with_tokens()
        .find(|element| element.text() == "//! d")
        .unwrap();
    assert_eq!(
        space_existence_type_between_tokens(&doc_comment, &find("fn")),
        SpaceRequirements::MustLineBreak
    );
}

#[test]
fn brace_balance() {
    assert!(has_proper_token_tree_brace_balance("{ a { b } }"));
    assert!(has_proper_token_tree_brace_balance("(a [b])"));
    assert!(!has_proper_token_tree_brace_balance("{ a { b }"));
    assert!(!has_proper_token_tree_brace_balance("{ a } b"));
    assert!(!has_proper_token_tree_brace_balance("a { }"));
    assert!(!has_proper_token_tree_brace_balance(""));
}

#[test]
fn collapsed_token_types() {
    let cases: [(&str, Option<(SyntaxKind, usize)>); 9] = [
        (">>=", Some((GTGTEQ, 3))),
        (">>", Some((GTGT, 2))),
        (">=", Some((GTEQ, 2))),
        ("<<=", Some((LTLTEQ, 3))),
        ("<=", Some((LTEQ, 2))),
        ("||", Some((OROR, 2))),
        ("1.2", Some((FLOAT_LITERAL, 3))),
        ("1.a", None),
        ("> >", None),
    ];
    for (text, expected) in cases {
        let mut builder = create_rust_psi_builder(text);
        assert_eq!(collapsed_token_type(&mut builder), expected, "{text}");
    }
}

#[test]
fn builder_utilities() {
    let mut builder = create_adapted_rust_psi_builder("foo :: bar");
    assert_eq!(builder.raw_lookup_text(0), "foo");
    assert_eq!(builder.raw_lookup_text(1), " ");
    assert_eq!(builder.raw_lookup_text(-1), "");
    let consumed = builder.probe(|b| {
        b.advance_lexer();
        b.token_type()
    });
    assert_eq!(consumed, Some(COLONCOLON.raw()));
    assert_eq!(builder.token_type(), Some(IDENTIFIER.raw()));
    assert!(!builder.rollback_if_false(|b| {
        b.advance_lexer();
        false
    }));
    assert_eq!(builder.token_text(), Some("foo"));
    assert!(builder.rollback_if_false(|b| b.consume_token(IDENTIFIER.raw())));
    assert_eq!(builder.token_type(), Some(COLONCOLON.raw()));
    let marker = builder.mark();
    builder.advance_lexer();
    assert!(!marker.close(&mut builder, false));
    assert_eq!(builder.token_type(), Some(COLONCOLON.raw()));
    builder.clear_frame();
    let frame = builder.state.current_frame().unwrap();
    assert_eq!((frame.error_reported_at, frame.last_variant_at), (-1, -1));
}

#[test]
fn generated_rules_on_adapted_builder() {
    let mut builder = create_adapted_rust_psi_builder("mut x");
    let marker = builder.mark();
    assert!(rust_parser_util::parse_simple_pat(&mut builder));
    marker.done(&mut builder, FILE.raw());
    let tree = SyntaxNode::new_detached(builder.build_tree());
    assert!(has_kind(&tree, PAT_IDENT));
}

#[test]
fn deeply_nested_input_terminates() {
    let text = format!("fn f() {{ {}1{} }}", "(".repeat(300), ")".repeat(300));
    let parse = file(&text);
    assert_eq!(parse.syntax_node().text(), text);
    let text = format!("type T = {}u8{};", "Vec<".repeat(200), ">".repeat(200));
    assert_eq!(file(&text).syntax_node().text(), text);
}

#[test]
fn unsafe_extern_block_with_qualified_items() {
    check_dump(
        "unsafe extern { safe static S: u8; unsafe static U: u8; }",
        r#"
FILE
  RsForeignModItemImpl(FOREIGN_MOD_ITEM)
    PsiElement(unsafe)('unsafe')
    PsiWhiteSpace(' ')
    RsExternAbiImpl(EXTERN_ABI)
      PsiElement(extern)('extern')
    PsiWhiteSpace(' ')
    PsiElement({)('{')
    PsiWhiteSpace(' ')
    RsConstantImpl(CONSTANT)
      PsiElement(safe_kw)('safe')
      PsiWhiteSpace(' ')
      PsiElement(static)('static')
      PsiWhiteSpace(' ')
      PsiElement(identifier)('S')
      PsiElement(:)(':')
      PsiWhiteSpace(' ')
      RsPathTypeImpl(PATH_TYPE)
        RsPathImpl(PATH)
          PsiElement(identifier)('u8')
      PsiElement(;)(';')
    PsiWhiteSpace(' ')
    RsConstantImpl(CONSTANT)
      PsiElement(unsafe)('unsafe')
      PsiWhiteSpace(' ')
      PsiElement(static)('static')
      PsiWhiteSpace(' ')
      PsiElement(identifier)('U')
      PsiElement(:)(':')
      PsiWhiteSpace(' ')
      RsPathTypeImpl(PATH_TYPE)
        RsPathImpl(PATH)
          PsiElement(identifier)('u8')
      PsiElement(;)(';')
    PsiWhiteSpace(' ')
    PsiElement(})('}')
"#,
    );
}

#[test]
fn modern_item_syntax() {
    let cases = [
        r#"unsafe extern "C" { pub safe fn f(x: u8) -> u8; safe static S: u8; unsafe fn g(); }"#,
        r#"pub unsafe extern "C" { pub unsafe static mut M: u8; pub safe static mut N: u8; }"#,
        "fn f() { unsafe extern { safe fn g(); } unsafe { g() } }",
        "fn safe() { let safe = 1; safe; }",
        "trait T { final fn f(&self) {} #[attr] final async fn g(&self) {} }",
        "fn f<T>(x: T) -> impl Fn(T) + use<'_, T, Self> { move |y| x(y) }",
        "type A = impl Sized + use<>;",
        r#"type F = unsafe extern "efiapi" fn(_: *mut u8, _: ...) -> u8;"#,
        "type F = extern \"C\" fn(u8, ...);",
        "fn f() { super let _ = g(); super::h(); }",
    ];
    for text in cases {
        assert_eq!(errors(text), Vec::<String>::new(), "{text}");
    }
    assert!(!errors("impl T for S { final fn f() {} }").is_empty());
    check_dump(
        "extern { safe fn f(); }",
        r#"
FILE
  RsForeignModItemImpl(FOREIGN_MOD_ITEM)
    RsExternAbiImpl(EXTERN_ABI)
      PsiElement(extern)('extern')
    PsiWhiteSpace(' ')
    PsiElement({)('{')
    PsiWhiteSpace(' ')
    RsFunctionImpl(FUNCTION)
      PsiElement(safe_kw)('safe')
      PsiWhiteSpace(' ')
      PsiElement(fn)('fn')
      PsiWhiteSpace(' ')
      PsiElement(identifier)('f')
      RsValueParameterListImpl(VALUE_PARAMETER_LIST)
        PsiElement(()('(')
        PsiElement())(')')
      PsiElement(;)(';')
    PsiWhiteSpace(' ')
    PsiElement(})('}')
"#,
    );
}

#[test]
fn precise_capturing() {
    let cases = [
        "fn f<'a, T>(x: &'a T) -> impl Iterator<Item = &'a T> + use<'a, T> { std::iter::once(x) }",
        "fn f() -> impl Sized + use<> {}",
        "fn f<const N: usize>() -> impl Sized + use<N,> {}",
        "fn f<'a>() -> impl use<'a> + Sized {}",
        "trait Service { fn handle<'a>(&self, req: &'a str) -> impl Sized + use<'_, Self>; }",
        "impl S { fn f<'a, T>(&'a self, t: T) -> impl Sized + use<'a, T, Self> { t } }",
    ];
    for text in cases {
        assert_eq!(errors(text), Vec::<String>::new(), "{text}");
    }
    assert!(!errors("fn f() -> impl Sized + use<'a T> {}").is_empty());
    assert!(!errors("fn f() -> impl Sized + use<1> {}").is_empty());
    check_dump(
        "type A = impl Sized + use<'a, T, Self>;",
        r#"
FILE
  RsTypeAliasImpl(TYPE_ALIAS)
    PsiElement(type)('type')
    PsiWhiteSpace(' ')
    PsiElement(identifier)('A')
    PsiWhiteSpace(' ')
    PsiElement(=)('=')
    PsiWhiteSpace(' ')
    RsTraitTypeImpl(TRAIT_TYPE)
      PsiElement(impl)('impl')
      PsiWhiteSpace(' ')
      RsPolyboundImpl(POLYBOUND)
        RsBoundImpl(BOUND)
          RsTraitRefImpl(TRAIT_REF)
            RsPathImpl(PATH)
              PsiElement(identifier)('Sized')
      PsiWhiteSpace(' ')
      PsiElement(+)('+')
      PsiWhiteSpace(' ')
      RsPreciseCapturingImpl(PRECISE_CAPTURING)
        PsiElement(use)('use')
        PsiElement(<)('<')
        RsLifetimeImpl(LIFETIME)
          PsiElement(QUOTE_IDENTIFIER)(''a')
        PsiElement(,)(',')
        PsiWhiteSpace(' ')
        RsPathImpl(PATH)
          PsiElement(identifier)('T')
        PsiElement(,)(',')
        PsiWhiteSpace(' ')
        RsPathImpl(PATH)
          PsiElement(Self)('Self')
        PsiElement(>)('>')
    PsiElement(;)(';')
"#,
    );
}

#[test]
fn outer_attributes_on_struct_pattern_fields() {
    check_dump(
        "fn f(S { #[cfg(a)] x, #[b] box y, #[c] 0: _ }: S) {}",
        r#"
FILE
  RsFunctionImpl(FUNCTION)
    PsiElement(fn)('fn')
    PsiWhiteSpace(' ')
    PsiElement(identifier)('f')
    RsValueParameterListImpl(VALUE_PARAMETER_LIST)
      PsiElement(()('(')
      RsValueParameterImpl(VALUE_PARAMETER)
        RsPatStructImpl(PAT_STRUCT)
          RsPathImpl(PATH)
            PsiElement(identifier)('S')
          PsiWhiteSpace(' ')
          PsiElement({)('{')
          PsiWhiteSpace(' ')
          RsPatFieldImpl(PAT_FIELD)
            RsOuterAttrImpl(OUTER_ATTR)
              PsiElement(#)('#')
              PsiElement([)('[')
              RsMetaItemImpl(META_ITEM)
                RsPathImpl(PATH)
                  PsiElement(identifier)('cfg')
                RsMetaItemArgsImpl(META_ITEM_ARGS)
                  PsiElement(()('(')
                  RsMetaItemImpl(META_ITEM)
                    RsPathImpl(PATH)
                      PsiElement(identifier)('a')
                  PsiElement())(')')
              PsiElement(])(']')
            PsiWhiteSpace(' ')
            RsPatBindingImpl(PAT_BINDING)
              PsiElement(identifier)('x')
          PsiElement(,)(',')
          PsiWhiteSpace(' ')
          RsPatFieldImpl(PAT_FIELD)
            RsOuterAttrImpl(OUTER_ATTR)
              PsiElement(#)('#')
              PsiElement([)('[')
              RsMetaItemImpl(META_ITEM)
                RsPathImpl(PATH)
                  PsiElement(identifier)('b')
              PsiElement(])(']')
            PsiWhiteSpace(' ')
            PsiElement(box)('box')
            PsiWhiteSpace(' ')
            RsPatBindingImpl(PAT_BINDING)
              PsiElement(identifier)('y')
          PsiElement(,)(',')
          PsiWhiteSpace(' ')
          RsPatFieldImpl(PAT_FIELD)
            RsOuterAttrImpl(OUTER_ATTR)
              PsiElement(#)('#')
              PsiElement([)('[')
              RsMetaItemImpl(META_ITEM)
                RsPathImpl(PATH)
                  PsiElement(identifier)('c')
              PsiElement(])(']')
            PsiWhiteSpace(' ')
            RsPatFieldFullImpl(PAT_FIELD_FULL)
              PsiElement(INTEGER_LITERAL)('0')
              PsiElement(:)(':')
              PsiWhiteSpace(' ')
              RsPatWildImpl(PAT_WILD)
                PsiElement(_)('_')
          PsiWhiteSpace(' ')
          PsiElement(})('}')
        PsiElement(:)(':')
        PsiWhiteSpace(' ')
        RsPathTypeImpl(PATH_TYPE)
          RsPathImpl(PATH)
            PsiElement(identifier)('S')
      PsiElement())(')')
    PsiWhiteSpace(' ')
    RsBlockImpl(BLOCK)
      PsiElement({)('{')
      PsiElement(})('}')
"#,
    );

    let parse = assert_no_errors(
        "fn f(s: S) { let S { home, #[cfg(unix)] #[allow(unused)] cache_dir, #[cfg(not(unix))] data: _, .. } = s; }",
    );
    let root = parse.syntax_node();
    assert_eq!(count_kind(&root, PAT_FIELD), 3);
    assert_eq!(count_kind(&root, OUTER_ATTR), 3);
}

#[test]
fn struct_pattern_recovers_at_field_attribute() {
    let parse = file("fn f() { let S { x: , #[a] y } = s; }");
    assert_eq!(
        parse
            .syntax_errors()
            .iter()
            .map(|error| error.message.as_str())
            .collect::<Vec<_>>(),
        ["<pattern> expected, got ','"]
    );
    let root = parse.syntax_node();
    let attributed = root
        .descendants()
        .filter(|node| node.kind() == PAT_FIELD.raw())
        .find(|field| has_kind(field, OUTER_ATTR))
        .expect("the field after the broken one keeps its attribute");
    assert!(has_kind(&attributed, PAT_BINDING));
}

#[test]
fn brace_macro_call_statement_continues_with_postfix_operator() {
    let parse = assert_no_errors(
        "fn f() -> usize {\n    m! { a }?;\n    m! { a }\n    .len();\n    m! { b } [1];\n    m! { c }\n    .into_value(span)\n}",
    );
    let root = parse.syntax_node();
    assert_eq!(count_kind(&root, TRY_EXPR), 1);
    assert_eq!(count_kind(&root, DOT_EXPR), 2);
    assert_eq!(count_kind(&root, MACRO_EXPR), 3);
    assert_eq!(count_kind(&root, ARRAY_EXPR), 1);
    assert_eq!(count_kind(&root, INDEX_EXPR), 0);
}
