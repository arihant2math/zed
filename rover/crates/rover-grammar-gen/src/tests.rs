use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::gen_parser::{ArgKind, ParserOutput};
use crate::grammar::{Grammar, KindClass};
use crate::writer::HEADER;
use crate::{Args, apply, gen_accessors, gen_ast, gen_parser, outputs, parse_args};

fn bnf_path() -> PathBuf {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    home.join("src/intellij-rust/src/main/grammars/RustParser.bnf")
}

fn rust_grammar() -> Grammar {
    crate::grammar::load(&bnf_path()).expect("RustParser.bnf should load")
}

/// A directory under the system temp dir, removed on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> TempDir {
        let path =
            std::env::temp_dir().join(format!("rover-grammar-gen-{name}-{}", std::process::id()));
        if path.exists() {
            std::fs::remove_dir_all(&path).expect("stale temp dir should be removable");
        }
        std::fs::create_dir_all(&path).expect("temp dir should be creatable");
        TempDir(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        if let Err(error) = std::fs::remove_dir_all(&self.0) {
            eprintln!("failed to remove {}: {error}", self.0.display());
        }
    }
}

#[test]
fn parses_every_rule_of_the_rust_grammar() {
    let text = std::fs::read_to_string(bnf_path()).unwrap();
    let rule_start =
        regex::Regex::new(r"(?m)^\s*((private|external|meta|left|inner|fake|upper)\s+)*\w+\s*::=")
            .unwrap();
    let grammar = rust_grammar();
    assert_eq!(grammar.rules.len(), rule_start.find_iter(&text).count());
    assert_eq!(grammar.rules.len(), 365);
    assert_eq!(grammar.rules[grammar.root()].name, "File");
    assert_eq!(grammar.token_defs.len(), 63);
    assert_eq!(grammar.token_for_text("::"), Some("COLONCOLON"));
    assert_eq!(grammar.token_for_text(">>="), Some("GTGTEQ"));
    assert_eq!(grammar.token_for_text("union"), None);
    assert_eq!(
        grammar.static_import_enum.as_deref(),
        Some("PathParsingMode")
    );

    let tokens = grammar
        .kinds
        .iter()
        .filter(|kind| kind.class == KindClass::Token)
        .count();
    let composites = grammar
        .kinds
        .iter()
        .filter(|kind| kind.class == KindClass::Composite)
        .count();
    assert_eq!((grammar.kinds.len(), tokens, composites), (332, 121, 208));
    let kind = |name: &str| grammar.kinds.iter().find(|kind| kind.name == name).unwrap();
    assert_eq!(kind("LBRACE").debug_name, "{");
    assert_eq!(kind("IDENTIFIER").debug_name, "identifier");
    assert_eq!(kind("BLOCK_COMMENT").debug_name, "<BLOCK_COMMENT>");
    assert!(kind("FN").is_keyword && kind("UNION").is_keyword && !kind("IDENTIFIER").is_keyword);
    assert!(
        kind("EOL_COMMENT").is_trivia
            && kind("WHITE_SPACE").is_trivia
            && !kind("SHEBANG_LINE").is_trivia
    );
    for name in [
        "MACRO_2",
        "COMPACT_TT",
        "TO_BE_UPPED",
        "DOC_CODE_FENCE_LANG",
        "QUOTE_IDENTIFIER",
        "FILE",
    ] {
        kind(name);
    }

    let extra_roots: Vec<&str> = (0..grammar.rules.len())
        .filter(|&rule| grammar.info[rule].extra_root)
        .map(|rule| grammar.rules[rule].name.as_str())
        .collect();
    assert_eq!(
        extra_roots,
        [
            "ExpressionCodeFragmentElement",
            "StatementCodeFragmentElement",
            "TypeReferenceCodeFragmentElement",
            "ValuePathCodeFragmentElement",
            "TypePathCodeFragmentElement",
            "ReplCodeFragmentElement",
            "MacroBody",
            "MacroArgument",
        ]
    );

    let types = gen_ast::ast_types(&grammar);
    let enums: Vec<&str> = types
        .iter()
        .filter(|&&(_, is_enum)| is_enum)
        .map(|&(rule, _)| grammar.rules[rule].name.as_str())
        .collect();
    assert_eq!(types.len(), 188);
    assert_eq!(enums, ["Pat", "TypeReference", "Expr", "Stmt"]);
    assert_eq!(grammar.stub_kinds.len(), 112);
    assert!(grammar.is_stubbed_kind("FUNCTION") && grammar.is_stubbed_kind("PATH_TYPE"));
    assert!(!grammar.is_stubbed_kind("PAT_IDENT"));
}

#[test]
fn classifies_expression_operators() {
    use crate::grammar::OperatorType::*;
    let grammar = rust_grammar();
    let info = grammar.expression.as_ref().unwrap();
    assert_eq!(grammar.rules[info.root].name, "Expr");
    assert_eq!(info.priority_count, 33);
    let operator = |name: &str| info.operator(grammar.rule(name).unwrap()).unwrap();
    assert_eq!(operator("AssignBinExpr").kind, Binary);
    assert!(operator("AssignBinExpr").right_associative);
    assert_eq!(
        operator("AssignBinExpr").tail.as_ref().unwrap().to_string(),
        "<<resetFlags>>"
    );
    assert_eq!(operator("UnaryExpr").kind, Prefix);
    assert_eq!(operator("LambdaExpr").kind, Prefix);
    assert_eq!(operator("CallExpr").kind, Postfix);
    assert_eq!(operator("FullRangeExpr").kind, Postfix);
    assert_eq!(operator("OpenRangeExpr").kind, Atom);
    // `NoStructLitExpr` is a synonym of `Expr` ending the rule.
    assert_eq!(operator("LetExpr").kind, Prefix);
    assert_eq!(operator("ForExpr").kind, Atom);
    assert_eq!(operator("PathExpr").priority, operator("CallExpr").priority);
    assert_eq!(
        operator("CastExpr").operator.as_ref().unwrap().to_string(),
        "<<isIncompleteBlockExpr>> (as | ':') ScalarTypeReference"
    );
}

#[test]
fn computes_psi_accessors() {
    use crate::psi::{AccessorKind, accessors};
    let grammar = rust_grammar();
    let names = |rule: &str| -> Vec<String> {
        accessors(&grammar, grammar.rule(rule).unwrap())
            .unwrap()
            .into_iter()
            .map(|accessor| accessor.name)
            .collect()
    };
    assert_eq!(names("PatConst"), ["expr"]);
    assert_eq!(names("ElseBranch"), ["if_expr", "block", "else_"]);
    assert_eq!(
        names("MatchArm"),
        [
            "outer_attr_list",
            "pat",
            "match_arm_guard",
            "expr",
            "fat_arrow",
            "comma"
        ]
    );
    assert_eq!(
        names("BinaryExpr"),
        ["expr_list", "binary_op", "left", "right"]
    );
    assert!(names("Block").contains(&"stmt_list".to_owned()));
    assert!(names("Block").contains(&"function_list".to_owned()));
    assert!(names("StructItem").contains(&"block_fields".to_owned()));
    let binary = accessors(&grammar, grammar.rule("BinaryExpr").unwrap()).unwrap();
    let expr = grammar.rule("Expr").unwrap();
    assert_eq!(binary[3].kind, AccessorKind::NthNode(expr, 1));
}

#[test]
fn generates_parser_semantics() {
    let grammar = rust_grammar();
    let output = gen_parser::generate(&grammar).unwrap();
    let code = &output.code;
    assert!(code.starts_with(HEADER));
    let function = |name: &str| -> &str {
        let start = code
            .find(&format!("fn {name}(builder"))
            .unwrap_or_else(|| panic!("missing parsing function {name}"));
        let end = code[start..].find("\n}\n").unwrap();
        &code[start..start + end]
    };
    let function_body = function("function");
    assert!(function_body.contains("Modifiers::UPPER, Some(FUNCTION.raw()), None"));
    assert!(function_body.contains(
        "builder.consume_tokens(2, &[FN.raw(), IDENTIFIER.raw()]);\n    let pinned = result;"
    ));
    let item = function("item");
    assert!(item.contains("Some(TO_BE_UPPED.raw()), Some(\"<item>\")"));
    assert!(item.contains(
        "builder.register_hook(Hook::LeftBinder(rust_parser_util::ADJACENT_LINE_COMMENTS));"
    ));
    assert!(function("root_item_with_recover").contains("Some(&root_item_recover)"));
    assert!(function("type_reference").contains("Modifiers::COLLAPSE"));
    assert!(function("path_segment").contains("Modifiers::LEFT, Some(PATH.raw())"));
    assert!(function("item_first").contains("consume_token_fast(SHA.raw())"));
    assert!(function("struct_item_0").contains("result || union(builder, level + 1)"));
    assert!(function("union").contains("rust_parser_util::union_keyword(builder, level + 1)"));
    assert!(function("macro_").contains("consume_token_text(\"macro_rules\")"));
    assert!(
        function("path_ident").contains("rust_parser_util::parse_path_ident(builder, level + 1)")
    );
    assert!(function("type_path_generic_args").contains(
        "rust_parser_util::path_mode(builder, level + 1, rust_parser_util::PathParsingMode::Type, rust_parser_util::TypeQualsMode::On, &path_impl)"
    ));
    assert!(function("comma_separated_list").contains("param(builder, level)"));
    let kernel = function("expr_0");
    assert!(kernel.contains("if priority < 3 && assign_bin_expr_0(builder, level + 1) {"));
    assert!(kernel.contains("expr(builder, level, 2)"));
    assert!(kernel.contains("Some(TRY_EXPR.raw()), result, true, None)"));
    assert!(function("unary_expr").contains("result = pinned && expr(builder, level, 29);"));
    for root in [
        "EXPRESSION_CODE_FRAGMENT_ELEMENT",
        "MACRO_BODY",
        "MACRO_ARGUMENT",
        "REPL_CODE_FRAGMENT_ELEMENT",
    ] {
        assert!(function("parse_root").contains(&format!("{root} =>")));
    }
    assert_eq!(
        output.externals["path_mode"],
        [
            ArgKind::Enum("PathParsingMode".to_owned()),
            ArgKind::Enum("TypeQualsMode".to_owned()),
            ArgKind::Parser,
        ]
    );
    assert!(output.externals.contains_key("eof"));
    assert!(output.binders.contains("ADJACENT_LINE_COMMENTS"));
}

#[test]
fn parses_command_line() {
    let args = parse_args(
        ["--bnf", "a.bnf", "--out-ast", "out", "--check"]
            .into_iter()
            .map(str::to_owned),
    )
    .unwrap();
    assert_eq!(args.bnf.as_deref(), Some(Path::new("a.bnf")));
    assert_eq!(args.out_ast.as_deref(), Some(Path::new("out")));
    assert!(args.check && args.out_parser.is_none());
    assert!(parse_args(["--bnf".to_owned()]).is_err());
    assert!(parse_args(["--bogus".to_owned()]).is_err());
}

#[test]
fn writes_and_checks_outputs() {
    let grammar = rust_grammar();
    let dir = TempDir::new("outputs");
    let args = Args {
        bnf: Some(bnf_path()),
        out_ast: Some(dir.path().join("generated")),
        out_parser: Some(dir.path().join("parser/generated_parser.rs")),
        out_psi_accessors: Some(dir.path().join("psi/generated_accessors.rs")),
        check: false,
    };
    let generated = outputs(&grammar, &args).unwrap();
    assert_eq!(generated.len(), 5);
    for (_, content) in &generated {
        assert!(content.starts_with(HEADER));
    }
    assert_eq!(apply(&generated, true).unwrap().len(), 5);
    assert_eq!(apply(&generated, false).unwrap().len(), 5);
    assert!(apply(&generated, true).unwrap().is_empty());
    assert_eq!(
        outputs(&rust_grammar(), &args).unwrap(),
        generated,
        "generation is deterministic"
    );

    let parser = dir.path().join("parser/generated_parser.rs");
    std::fs::write(&parser, "// stale").unwrap();
    assert_eq!(apply(&generated, true).unwrap(), [parser]);

    let only_ast = Args {
        out_parser: None,
        out_psi_accessors: None,
        ..args
    };
    assert_eq!(outputs(&grammar, &only_ast).unwrap().len(), 3);
}

/// A `rust_parser_util` with the signatures the generated parser calls.
fn parser_util_stub(output: &ParserOutput) -> String {
    let mut code = String::from(
        "use crate::builder::{Binder, Parser, PsiBuilder, TokenTextGetter};\n\
         use crate::green::RawSyntaxKind;\n\n\
         fn bind_left(tokens: &[RawSyntaxKind], _: bool, _: &TokenTextGetter<'_>) -> usize {\n    tokens.len()\n}\n\n",
    );
    for binder in &output.binders {
        writeln!(code, "pub static {binder}: Binder = &bind_left;\n").unwrap();
    }
    for (name, variants) in &output.enums {
        let variants: Vec<&str> = variants.iter().map(String::as_str).collect();
        writeln!(
            code,
            "#[derive(Debug, Clone, Copy)]\npub enum {name} {{\n    {},\n}}\n",
            variants.join(",\n    ")
        )
        .unwrap();
    }
    for (name, args) in &output.externals {
        let mut params = String::new();
        for arg in args {
            params.push_str(match arg {
                ArgKind::Parser => ", _: Parser<'_>",
                ArgKind::Str => ", _: &'static str",
                ArgKind::Enum(name) => {
                    write!(params, ", _: {name}").unwrap();
                    continue;
                }
            });
        }
        writeln!(
            code,
            "pub fn {name}(_builder: &mut PsiBuilder, _level: i32{params}) -> bool {{\n    false\n}}\n"
        )
        .unwrap();
    }
    code
}

const HARNESS_LIB: &str = r#"#![deny(warnings)]

extern crate self as rover_syntax;

pub use syntax::{ast_traits, builder, green, red, token_set};

pub mod generated {
    pub mod nodes;
    pub mod stub_kinds;
    pub mod syntax_kind;
}

pub mod parser {
    pub mod generated_parser;
    pub mod rust_parser_util;
}

pub mod psi {
    pub mod element;
    pub mod generated_accessors;
}

#[cfg(test)]
mod tests {
    use crate::builder::{PsiBuilder, PsiBuilderConfig};
    use crate::generated::nodes::{RsExpr, RsFunction, RsTypeReference};
    use crate::generated::stub_kinds::{STUBBED_KINDS, stub_kind_info};
    use crate::generated::syntax_kind::SyntaxKind;
    use crate::parser::generated_parser::{EXTENDS_SETS, parse};
    use crate::ast_traits::AstNode;
    use crate::green::RawSyntaxKind;
    use crate::token_set::TokenSet;

    fn token_name(kind: RawSyntaxKind) -> &'static str {
        SyntaxKind::from_raw(kind).map_or("?", SyntaxKind::debug_name)
    }

    static CONFIG: PsiBuilderConfig = PsiBuilderConfig {
        whitespaces: TokenSet::new(&[SyntaxKind::WHITE_SPACE.raw()]),
        comments: TokenSet::new(&[SyntaxKind::EOL_COMMENT.raw()]),
        error_kind: SyntaxKind::ERROR.raw(),
        dummy_block_kind: SyntaxKind::DUMMY_BLOCK.raw(),
        braces: None,
        left_bound_kinds: TokenSet::EMPTY,
        lazy_kinds: TokenSet::EMPTY,
        lazy_parser: None,
        extends_sets: EXTENDS_SETS,
        case_sensitive: true,
        token_name,
    };

    #[test]
    fn kinds_round_trip() {
        for kind in SyntaxKind::ALL {
            assert_eq!(SyntaxKind::from_u16(kind.to_u16()), Some(kind));
            assert_eq!(SyntaxKind::from_raw(kind.into()), Some(kind));
        }
        assert_eq!(SyntaxKind::from_u16(SyntaxKind::ALL.len() as u16), None);
        assert!(SyntaxKind::FN.is_keyword() && SyntaxKind::FN.is_token());
        assert!(!SyntaxKind::FUNCTION.is_token());
        assert!(RsExpr::can_cast(SyntaxKind::CALL_EXPR.raw()));
        assert!(!RsExpr::can_cast(SyntaxKind::FUNCTION.raw()));
        assert!(RsTypeReference::can_cast(SyntaxKind::PATH_TYPE.raw()));
        assert!(RsFunction::can_cast(SyntaxKind::FUNCTION.raw()));
        assert!(STUBBED_KINDS.contains(SyntaxKind::FUNCTION.raw()));
        assert_eq!(stub_kind_info(SyntaxKind::FUNCTION).and_then(|info| info.stub_class), Some("RsFunctionStub"));
    }

    #[test]
    fn parses_a_type_reference_fragment() {
        let lexemes = [(SyntaxKind::EXCL.raw(), rover_base::text::TextSize::new(1))];
        let mut builder = PsiBuilder::new(&CONFIG, "!", lexemes);
        parse(&mut builder, SyntaxKind::TYPE_REFERENCE_CODE_FRAGMENT_ELEMENT);
        let root = crate::red::SyntaxNode::new_detached(builder.build_tree());
        assert_eq!(root.kind(), SyntaxKind::TYPE_REFERENCE_CODE_FRAGMENT_ELEMENT.raw());
        let child = root.first_child().unwrap();
        assert_eq!(child.kind(), SyntaxKind::NEVER_TYPE.raw());
        assert!(RsTypeReference::cast(child).is_some());
    }
}
"#;

const ELEMENT_MOCK: &str = r#"use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;

pub struct PsiNode<N>(N);

impl<N: AstNode> PsiNode<N> {
    pub fn stub_child<C: AstNode>(&self, _db: &RoverDb, ast: impl FnOnce(&N) -> Option<C>) -> Option<PsiNode<C>> {
        ast(&self.0).map(PsiNode)
    }

    pub fn stub_children<C: AstNode, I: IntoIterator<Item = C>>(
        &self,
        _db: &RoverDb,
        ast: impl FnOnce(&N) -> I,
    ) -> Vec<PsiNode<C>> {
        ast(&self.0).into_iter().map(PsiNode).collect()
    }
}
"#;

/// Compiles the generated AST, parser and accessors against the real `rover-syntax` runtime
/// (with a stubbed `rust_parser_util` and mocked `rover-core`/`rover-db` handles) and runs a
/// smoke test over the result.
#[test]
#[allow(
    clippy::disallowed_methods,
    reason = "the test blocks on a nested cargo build"
)]
fn generated_code_compiles_against_rover_syntax() {
    let grammar = rust_grammar();
    let parser = gen_parser::generate(&grammar).unwrap();
    let dir = TempDir::new("harness");
    let root = dir.path();
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let syntax_dir = manifest_dir.join("../rover-syntax").canonicalize().unwrap();
    let base_dir = manifest_dir.join("../rover-base").canonicalize().unwrap();
    let workspace_lock = manifest_dir.join("../../Cargo.lock");
    let files = [
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"harness\", \"rover-db\"]\nresolver = \"2\"\n".to_owned(),
        ),
        (
            "harness/Cargo.toml",
            format!(
                "[package]\nname = \"harness\"\nversion = \"0.0.0\"\nedition = \"2024\"\n\n[dependencies]\n\
                 syntax = {{ package = \"rover-syntax\", path = {:?} }}\nrover-base = {{ path = {:?} }}\n\
                 rover-db = {{ path = \"../rover-db\" }}\n",
                syntax_dir.display().to_string(),
                base_dir.display().to_string()
            ),
        ),
        ("harness/src/lib.rs", HARNESS_LIB.to_owned()),
        (
            "harness/src/generated/syntax_kind.rs",
            gen_ast::syntax_kind(&grammar),
        ),
        (
            "harness/src/generated/nodes.rs",
            gen_ast::nodes(&grammar).unwrap(),
        ),
        (
            "harness/src/generated/stub_kinds.rs",
            gen_ast::stub_kinds(&grammar),
        ),
        (
            "harness/src/parser/generated_parser.rs",
            parser.code.clone(),
        ),
        (
            "harness/src/parser/rust_parser_util.rs",
            parser_util_stub(&parser),
        ),
        ("harness/src/psi/element.rs", ELEMENT_MOCK.to_owned()),
        (
            "harness/src/psi/generated_accessors.rs",
            gen_accessors::generate(&grammar).unwrap(),
        ),
        (
            "rover-db/Cargo.toml",
            "[package]\nname = \"rover-db\"\nversion = \"0.0.0\"\nedition = \"2024\"\n".to_owned(),
        ),
        ("rover-db/src/lib.rs", "pub struct RoverDb;\n".to_owned()),
    ];
    for (path, content) in files {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    }
    if workspace_lock.exists() {
        std::fs::copy(&workspace_lock, root.join("Cargo.lock")).unwrap();
    }
    let target_dir = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| manifest_dir.join("../../target"))
        .join("rover-grammar-gen-harness");
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let output = Command::new(cargo)
        .args(["test", "--offline", "--quiet", "-p", "harness"])
        .current_dir(root)
        .env("CARGO_TARGET_DIR", target_dir)
        .output()
        .expect("cargo should run");
    assert!(
        output.status.success(),
        "generated code failed to build or test:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn collapses_rules_calling_external_utilities() {
    let grammar = rust_grammar();
    let rule = |name: &str| grammar.rule(name).unwrap();
    assert!(grammar.collapsible(rule("TypePathGenericArgs")));
    assert!(grammar.collapsible(rule("Expr")));
    assert!(grammar.collapsible(rule("PathStart")));
    assert!(!grammar.collapsible(rule("RetType")));
    assert!(!grammar.collapsible(rule("FnPointerType")));
}

#[test]
fn computes_first_sets() {
    use crate::first::rule_first;
    let grammar = rust_grammar();
    let rule = |name: &str| grammar.rule(name).unwrap();
    let checkable = |name: &str, opaque: bool| {
        rule_first(&grammar, rule(name), opaque)
            .checkable()
            .map(|tokens| tokens.iter().cloned().collect::<Vec<_>>())
    };
    assert_eq!(checkable("Inc", true), Some(vec!["PLUS".to_owned()]));
    assert_eq!(
        checkable("AddBinOp", true),
        Some(vec!["MINUS".to_owned(), "PLUS".to_owned()])
    );
    // `&'::'` narrows the FIRST set of the rest of the sequence.
    assert_eq!(
        checkable("ColonTypeArgumentList", true),
        Some(vec!["COLONCOLON".to_owned()])
    );
    // Public rules are opaque.
    assert_eq!(checkable("FnPointerType", true), None);
    assert_eq!(checkable("SelfParameter", true), None);
    assert_eq!(
        checkable("PrefixIncExpr", false),
        Some(vec!["PLUS".to_owned(), "SHA".to_owned()])
    );
    // Rules that can match nothing or start with an external utility cannot be checked.
    assert_eq!(checkable("File", true), None);
    assert_eq!(checkable("LetExpr", false), None);
}
