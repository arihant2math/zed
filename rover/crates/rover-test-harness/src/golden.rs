//! External golden fixtures from `src/test/resources` of intellij-rust and serializers
//! producing the same text as IntelliJ: `DebugUtil.psiToString` for syntax trees,
//! `LexerTestCase.printTokens` for tokens and `DebugUtil.stubTreeToString` for stub trees. MIR
//! dumps come from the engine through [`TestEngineHooks::mir_dump`].
//!
//! [`TestEngineHooks::mir_dump`]: crate::hooks::TestEngineHooks::mir_dump

use std::path::{Path, PathBuf};

use rover_base::ids::FileId;
use rover_core::stubs::stub_implementations::{RsStubNode, RsStubPayload};
use rover_db::stubs::StubTree;
use rover_syntax::doc_syntax::rs_doc_comment_element_type::RsDocCommentElementType;
use rover_syntax::generated::SyntaxKind::{self, *};
use rover_syntax::lexer::{
    Lexer, RsEscapesLexer, RsHighlightingLexer, RsLexer, TokenType, tokenize,
};
use rover_syntax::parser::{Parse, RsFile, parse_doc_link_path, parse_file};
use rover_syntax::red::{SyntaxElement, SyntaxNode, WalkEvent};
use rover_syntax::token_type::{RS_COMMENTS, RS_DOC_COMMENTS};

use crate::util::{
    assert_same_lines_with_file, camel_or_words_to_snake, convert_line_separators,
    test_resources_dir,
};

/// A directory of golden fixtures below `src/test/resources`, e.g.
/// `org/rust/lang/core/parser/fixtures/complete`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoldenDir {
    path: PathBuf,
    /// The directory of Rover's versions of the fixtures, see [`rover_resources_dir`].
    overrides: Option<PathBuf>,
}

impl GoldenDir {
    pub fn new(relative: &str) -> GoldenDir {
        GoldenDir {
            path: test_resources_dir().join(relative),
            overrides: Some(rover_resources_dir().join(relative)),
        }
    }

    pub fn at(path: impl Into<PathBuf>) -> GoldenDir {
        GoldenDir {
            path: path.into(),
            overrides: None,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn exists(&self) -> bool {
        self.path.is_dir()
    }

    /// The fixture of the test `test_name` (a Kotlin test name like `test fn` or a snake case
    /// name), `getTestName(true)`.
    pub fn case(&self, test_name: &str) -> GoldenCase {
        let name = camel_or_words_to_snake(test_name);
        let name = name.strip_prefix("test_").unwrap_or(&name).to_owned();
        GoldenCase {
            dir: self.path.clone(),
            overrides: self.overrides.clone(),
            name,
        }
    }

    /// The names of all fixtures with extension `ext`, sorted.
    pub fn names(&self, ext: &str) -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(&self.path) else {
            return Vec::new();
        };
        let mut names: Vec<String> = entries
            .filter_map(|entry| entry.ok().map(|it| it.path()))
            .filter(|path| path.extension().is_some_and(|it| it == ext))
            .filter_map(|path| Some(path.file_stem()?.to_str()?.to_owned()))
            .collect();
        names.sort();
        names
    }
}

/// Rover's versions of intellij-rust fixtures whose expected output intentionally differs from
/// intellij-rust, mirroring `src/test/resources`. Each such file is listed in its directory's
/// `README.md` with the reason of the difference.
pub fn rover_resources_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("resources")
}

/// The files of one golden test: `<name>.rs` and `<name>.txt` and friends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoldenCase {
    dir: PathBuf,
    overrides: Option<PathBuf>,
    name: String,
}

impl GoldenCase {
    pub fn name(&self) -> &str {
        &self.name
    }

    /// `pathToSourceTestFile` for extension `ext`: Rover's version of the file if there is one.
    pub fn path(&self, ext: &str) -> PathBuf {
        let file_name = format!("{}.{ext}", self.name);
        self.overrides
            .as_ref()
            .map(|overrides| overrides.join(&file_name))
            .filter(|path| path.is_file())
            .unwrap_or_else(|| self.dir.join(file_name))
    }

    /// `pathToGoldTestFile`.
    pub fn gold_path(&self) -> PathBuf {
        self.path("txt")
    }

    /// The contents of `<name>.<ext>` with line separators converted.
    #[track_caller]
    pub fn load(&self, ext: &str) -> String {
        let path = self.path(ext);
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
        convert_line_separators(&text)
    }

    pub fn try_load(&self, ext: &str) -> Option<String> {
        std::fs::read_to_string(self.path(ext))
            .ok()
            .map(|it| convert_line_separators(&it))
    }

    /// `assertSameLinesWithFile(<name>.<ext>, actual)`.
    #[track_caller]
    pub fn assert_matches(&self, ext: &str, actual: &str) {
        assert_same_lines_with_file(&self.path(ext), actual);
    }
}

fn kind(raw: rover_syntax::green::RawSyntaxKind) -> SyntaxKind {
    SyntaxKind::from_raw(raw).expect("invariant: Rust trees only contain Rust kinds")
}

/// The name of the PSI class of a composite element, e.g. `RsFunctionImpl`.
pub fn psi_class_name(kind: SyntaxKind) -> String {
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

fn escape_token_text(text: &str) -> String {
    text.replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('\t', "\\t")
}

/// `DebugUtil.psiToString(file, skipWhitespaces = false)`: the tree with doc comments expanded
/// into their Markdown trees, as in the parser fixtures.
pub fn psi_to_string(root: &SyntaxNode) -> String {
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
                        if node.is_root() && base > 0 {
                            continue;
                        }
                        let line = if node.is_root() {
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
                        out.push_str(&format!("{indent}{line}\n"));
                        depth += 1;
                        empty.push(true);
                    }
                    SyntaxElement::Token(token) => {
                        if RS_DOC_COMMENTS.contains(k.raw()) {
                            out.push_str(&format!("{indent}PsiComment({})\n", k.debug_name()));
                            if let Some(doc) = RsDocCommentElementType::do_parse_contents(
                                k,
                                token.text(),
                                &parse_doc_link_path,
                            ) {
                                dump_node(&SyntaxNode::new_detached(doc), depth + 1, out);
                            }
                            continue;
                        }
                        let text = escape_token_text(token.text());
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

/// Whether a tree has a `PsiErrorElement`, `RsParsingTestCaseBase.hasError`.
pub fn has_error(root: &SyntaxNode) -> bool {
    root.descendants().any(|it| it.kind() == ERROR.raw())
}

/// Parses `text` as a standalone file, like `ParsingTestCase` does with fixture texts.
pub fn parse_test_file(text: &str) -> Parse<RsFile> {
    parse_file(text, FileId(0))
}

/// The name of a token type in lexer dumps.
pub fn token_type_name(token_type: TokenType) -> &'static str {
    match token_type {
        TokenType::Rust(kind) => kind.debug_name(),
        TokenType::ValidStringEscape => "VALID_STRING_ESCAPE_TOKEN",
        TokenType::InvalidCharacterEscape => "INVALID_CHARACTER_ESCAPE_TOKEN",
        TokenType::InvalidUnicodeEscape => "INVALID_UNICODE_ESCAPE_TOKEN",
    }
}

/// `LexerTestCase.printTokens`: one `TYPE ('text')` line per token.
pub fn print_tokens<'a, L: Lexer<'a>>(
    text: &'a str,
    lexer: L,
    name: impl Fn(L::TokenType) -> &'static str,
) -> String {
    tokenize(text, lexer)
        .map(|(token_type, token_text)| {
            format!(
                "{} ('{}')\n",
                name(token_type),
                token_text.replace('\n', "\\n")
            )
        })
        .collect()
}

/// The token dump of `text` lexed by [`RsLexer`].
pub fn print_rust_tokens(text: &str) -> String {
    print_tokens(text, RsLexer::default(), SyntaxKind::debug_name)
}

/// The name of a stub class, e.g. `RsFunctionStub`.
pub fn stub_class_name(payload: &RsStubPayload) -> &'static str {
    match payload {
        RsStubPayload::File(_) => "RsFileStub",
        RsStubPayload::Placeholder => "RsPlaceholderStub",
        RsStubPayload::ExternCrateItem(_) => "RsExternCrateItemStub",
        RsStubPayload::UseItem(_) => "RsUseItemStub",
        RsStubPayload::UseSpeck(_) => "RsUseSpeckStub",
        RsStubPayload::StructItem(_) => "RsStructItemStub",
        RsStubPayload::EnumItem(_) => "RsEnumItemStub",
        RsStubPayload::EnumVariant(_) => "RsEnumVariantStub",
        RsStubPayload::ModDeclItem(_) => "RsModDeclItemStub",
        RsStubPayload::ModItem(_) => "RsModItemStub",
        RsStubPayload::TraitItem(_) => "RsTraitItemStub",
        RsStubPayload::ImplItem(_) => "RsImplItemStub",
        RsStubPayload::TraitAlias(_) => "RsTraitAliasStub",
        RsStubPayload::Function(_) => "RsFunctionStub",
        RsStubPayload::Constant(_) => "RsConstantStub",
        RsStubPayload::TypeAlias(_) => "RsTypeAliasStub",
        RsStubPayload::ForeignMod(_) => "RsForeignModStub",
        RsStubPayload::NamedFieldDecl(_) => "RsNamedFieldDeclStub",
        RsStubPayload::Alias(_) => "RsAliasStub",
        RsStubPayload::Path(_) => "RsPathStub",
        RsStubPayload::TypeParameter(_) => "RsTypeParameterStub",
        RsStubPayload::ConstParameter(_) => "RsConstParameterStub",
        RsStubPayload::ValueParameter(_) => "RsValueParameterStub",
        RsStubPayload::SelfParameter(_) => "RsSelfParameterStub",
        RsStubPayload::RefLikeType(_) => "RsRefLikeTypeStub",
        RsStubPayload::FnPointerType(_) => "RsFnPointerTypeStub",
        RsStubPayload::TraitType(_) => "RsTraitTypeStub",
        RsStubPayload::PathType(_) => "RsPathTypeStub",
        RsStubPayload::ArrayType(_) => "RsArrayTypeStub",
        RsStubPayload::Lifetime(_) => "RsLifetimeStub",
        RsStubPayload::LifetimeParameter(_) => "RsLifetimeParameterStub",
        RsStubPayload::Macro(_) => "RsMacroStub",
        RsStubPayload::Macro2(_) => "RsMacro2Stub",
        RsStubPayload::MacroCall(_) => "RsMacroCallStub",
        RsStubPayload::InnerAttr(_) => "RsInnerAttrStub",
        RsStubPayload::MetaItem(_) => "RsMetaItemStub",
        RsStubPayload::MetaItemArgs(_) => "RsMetaItemArgsStub",
        RsStubPayload::BinaryOp(_) => "RsBinaryOpStub",
        RsStubPayload::ExprStmt(_) => "RsExprStmtStub",
        RsStubPayload::LetDecl(_) => "RsLetDeclStub",
        RsStubPayload::BlockExpr(_) => "RsBlockExprStub",
        RsStubPayload::LitExpr(_) => "RsLitExprStub",
        RsStubPayload::UnaryExpr(_) => "RsUnaryExprStub",
        RsStubPayload::Polybound(_) => "RsPolyboundStub",
        RsStubPayload::Vis(_) => "RsVisStub",
    }
}

/// `DebugUtil.stubTreeToString`: `KIND:StubClass` per stub, just `StubClass` for a file stub.
pub fn stub_tree_to_string(tree: &StubTree) -> String {
    fn go(stub: RsStubNode<'_>, depth: usize, out: &mut String) {
        out.push_str(&"  ".repeat(depth));
        if !matches!(stub.payload(), RsStubPayload::File(_)) {
            out.push_str(stub.kind().debug_name());
            out.push(':');
        }
        out.push_str(stub_class_name(stub.payload()));
        out.push('\n');
        for child in stub.children() {
            go(child, depth + 1, out);
        }
    }
    let mut out = String::new();
    if let Some(root) = RsStubNode::root(tree) {
        go(root, 0, &mut out);
    }
    out
}

/// The fixture directories of the golden test suites.
pub mod dirs {
    pub const PARSER_COMPLETE: &str = "org/rust/lang/core/parser/fixtures/complete";
    pub const PARSER_PARTIAL: &str = "org/rust/lang/core/parser/fixtures/partial";
    pub const LEXER: &str = "org/rust/lang/core/lexer/fixtures";
    pub const LEXER_HIGHLIGHTING: &str = "org/rust/lang/core/lexer/fixtures/highlighting";
    pub const LEXER_ESCAPES: &str = "org/rust/lang/core/lexer/fixtures/escapes";
    pub const STUBS: &str = "org/rust/lang/core/stubs/fixtures";
    pub const MIR: &str = "org/rust/lang/core/mir/fixtures";
    pub const FOLDING: &str = "org/rust/ide/folding/fixtures";
    pub const FORMATTER: &str = "org/rust/ide/formatter/fixtures";
    pub const TYPING_LINE_COMMENT: &str = "org/rust/ide/typing/lineComment/fixtures";
    pub const MOVE: &str = "org/rust/ide/refactoring/move/fixtures";
    pub const ANNOTATOR: &str = "org/rust/ide/annotator/fixtures";
    pub const RUN_CONFIGURATION_PRODUCERS: &str = "org/rust/cargo/runconfig/producers/fixtures";
}

/// `RsParsingTestCaseBase.doTest(checkResult)`: parses `<name>.rs` and compares the tree with
/// `<name>.txt`. Returns whether the file has parse errors.
#[track_caller]
pub fn check_parsing_golden(case: &GoldenCase) -> bool {
    let text = case.load("rs");
    let parse = parse_test_file(text.trim());
    let root = parse.syntax_node();
    case.assert_matches("txt", psi_to_string(&root).trim_end());
    has_error(&root)
}

/// `LexerTestCase.doFileTest("rs")` with the Rust lexer.
#[track_caller]
pub fn check_lexer_golden(case: &GoldenCase) {
    let text = case.load("rs");
    case.assert_matches("txt", print_rust_tokens(text.trim()).trim_end());
}

/// `LexerTestCaseBase.doTest(lexer)` with an escapes lexer.
#[track_caller]
pub fn check_escapes_lexer_golden(case: &GoldenCase, lexer: RsEscapesLexer) {
    let text = case.load("rs");
    let tokens = print_tokens(text.trim(), lexer.lexer(), token_type_name);
    case.assert_matches("txt", tokens.trim_end());
}

/// `LexerTestCaseBase.doTest()` with the highlighting lexer.
#[track_caller]
pub fn check_highlighting_lexer_golden(case: &GoldenCase) {
    let text = case.load("rs");
    let tokens = print_tokens(text.trim(), RsHighlightingLexer::default(), token_type_name);
    case.assert_matches("txt", tokens.trim_end());
}

#[cfg(test)]
mod tests {
    use rover_core::stubs::stub_builder::RsStubBuilder;

    use super::*;

    #[test]
    fn psi_dump_format() {
        let root = parse_test_file("fn main() {}").syntax_node();
        assert_eq!(
            psi_to_string(&root),
            "FILE\n  RsFunctionImpl(FUNCTION)\n    PsiElement(fn)('fn')\n    PsiWhiteSpace(' ')\n    PsiElement(identifier)('main')\n    RsValueParameterListImpl(VALUE_PARAMETER_LIST)\n      PsiElement(()('(')\n      PsiElement())(')')\n    PsiWhiteSpace(' ')\n    RsBlockImpl(BLOCK)\n      PsiElement({)('{')\n      PsiElement(})('}')\n"
        );
        assert!(!has_error(&root));
        assert!(has_error(&parse_test_file("fn main(").syntax_node()));
    }

    #[test]
    fn token_dump_format() {
        assert_eq!(
            print_rust_tokens("fn a\n"),
            "fn ('fn')\nWHITE_SPACE (' ')\nidentifier ('a')\nWHITE_SPACE ('\\n')\n"
        );
    }

    #[test]
    fn stub_dump_format() {
        let root = parse_test_file("fn foo<'a>(x: &'a str) -> i32 { 32 }").syntax_node();
        let tree = RsStubBuilder::build(&root);
        assert_eq!(
            stub_tree_to_string(&tree),
            "RsFileStub\n  FUNCTION:RsFunctionStub\n    TYPE_PARAMETER_LIST:RsPlaceholderStub\n      LIFETIME_PARAMETER:RsLifetimeParameterStub\n    VALUE_PARAMETER_LIST:RsPlaceholderStub\n      VALUE_PARAMETER:RsValueParameterStub\n        REF_LIKE_TYPE:RsRefLikeTypeStub\n          LIFETIME:RsLifetimeStub\n          PATH_TYPE:RsPathTypeStub\n            PATH:RsPathStub\n    RET_TYPE:RsPlaceholderStub\n      PATH_TYPE:RsPathTypeStub\n        PATH:RsPathStub\n"
        );
    }

    #[test]
    fn case_names() {
        let dir = GoldenDir::at("/tmp/fixtures");
        assert_eq!(dir.case("test fn").name(), "fn");
        assert_eq!(dir.case("testUseItem").name(), "use_item");
        assert_eq!(
            dir.case("test fn").gold_path(),
            PathBuf::from("/tmp/fixtures/fn.txt")
        );
    }

    #[test]
    fn intellij_parser_fixtures() {
        let complete = GoldenDir::new(dirs::PARSER_COMPLETE);
        if !complete.exists() {
            eprintln!("intellij-rust fixtures not found, skipping");
            return;
        }
        let names = complete.names("rs");
        assert!(names.len() > 50, "{}", names.len());
        let mut checked = 0;
        for name in names.iter().take(20) {
            let case = complete.case(name);
            if name == "trait_aliases" || case.try_load("txt").is_none() {
                continue;
            }
            let has_errors = check_parsing_golden(&case);
            assert_eq!(has_errors, name == "block_cast_expr", "{name}");
            checked += 1;
        }
        assert!(checked > 10);
        let partial = GoldenDir::new(dirs::PARSER_PARTIAL);
        let case = partial.case(&partial.names("rs")[0]);
        assert!(check_parsing_golden(&case));
    }

    #[test]
    fn intellij_lexer_fixtures() {
        let dir = GoldenDir::new(dirs::LEXER);
        if !dir.exists() {
            eprintln!("intellij-rust fixtures not found, skipping");
            return;
        }
        for name in ["comments", "identifiers", "numbers", "keywords"] {
            check_lexer_golden(&dir.case(name));
        }
    }

    #[test]
    fn golden_mismatch_is_reported() {
        let dir = std::env::temp_dir().join(format!("rover-golden-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), "expected\r\n").unwrap();
        let case = GoldenDir::at(&dir).case("a");
        case.assert_matches("txt", "expected");
        let message = crate::util::expect_panic(|| case.assert_matches("txt", "actual"));
        assert!(message.contains("--- expected\nexpected"), "{message}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
