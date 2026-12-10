//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/stubs/StubImplementations.kt
//!
//! Builds the stub tree of a Rust file: the stub builder of `RsFileStub.Type`, the
//! `shouldCreateStub` rules of the stub element types and `BlockMayHaveStubsHeuristic`.

use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_db::stubs::{StubTree, StubTreeBuilder};
use rover_syntax::generated::SyntaxKind::{self, *};
use rover_syntax::lexer::lex;
use rover_syntax::ptr::SyntaxNodePtr;
use rover_syntax::red::SyntaxNode;
use rover_syntax::token_set::TokenSet;
use rover_syntax::token_type::{
    RS_COMMENTS, RS_DOC_COMMENTS, RS_ITEMS, RS_MOD_OR_FILE, token_set_of,
};

use crate::stubs::stub_implementations::{
    RsFileStub, RsStubPayload, StubCreationRule, stub_creation_rule,
};

/// Builds the stub tree of the file `root`, the stub builder registered with
/// [`rover_db::RoverDb::set_stub_builder`].
pub fn build_stub_tree(_file_id: FileId, root: &SyntaxNode) -> Option<StubTree> {
    Some(RsStubBuilder::build(root))
}

/// Walks a syntax tree and creates a stub for every node whose element type wants one, skipping
/// macro bodies, macro arguments, doc comments and function bodies without items.
pub struct RsStubBuilder {
    builder: StubTreeBuilder<RsStubPayload>,
}

enum Step {
    Visit {
        node: SyntaxNode,
        parent_is_stub: bool,
    },
    Finish,
}

impl RsStubBuilder {
    pub fn build(root: &SyntaxNode) -> StubTree {
        let mut this = RsStubBuilder {
            builder: StubTreeBuilder::new(
                SyntaxNodePtr::new(root),
                RsStubPayload::File(RsFileStub::create(root)),
            ),
        };
        let mut stack = Vec::new();
        push_children(&mut stack, root, true, true);
        while let Some(step) = stack.pop() {
            match step {
                Step::Visit {
                    node,
                    parent_is_stub,
                } => this.visit(&mut stack, node, parent_is_stub),
                Step::Finish => this.builder.finish_node(),
            }
        }
        this.builder.finish()
    }

    fn visit(&mut self, stack: &mut Vec<Step>, node: SyntaxNode, parent_is_stub: bool) {
        let kind = SyntaxKind::from_raw(node.kind());
        // Computed once and used both for the function attributes and to skip the body, like
        // `computeAndCache` and `getAndClearCached`.
        let body_may_have_stubs = kind != Some(FUNCTION)
            || block_child(&node)
                .is_none_or(|block| BlockMayHaveStubsHeuristic::block_may_have_stubs(&block));
        let is_stub = kind
            .and_then(stub_creation_rule)
            .is_some_and(|rule| should_create_stub(rule, &node, parent_is_stub));
        if is_stub {
            self.builder.start_node(
                SyntaxNodePtr::new(&node),
                RsStubPayload::create(&node, body_may_have_stubs),
            );
            stack.push(Step::Finish);
        }
        push_children(stack, &node, is_stub, body_may_have_stubs);
    }
}

fn push_children(
    stack: &mut Vec<Step>,
    parent: &SyntaxNode,
    parent_is_stub: bool,
    body_may_have_stubs: bool,
) {
    let children: Vec<SyntaxNode> = parent
        .children()
        .filter(|child| !skip_child_processing(parent, child, body_may_have_stubs))
        .collect();
    stack.extend(children.into_iter().rev().map(|node| Step::Visit {
        node,
        parent_is_stub,
    }));
}

/// `skipChildProcessingWhenBuildingStubs`. If a function body is skipped, its block must not
/// want a stub, which [`StubCreationRule::Block`] guarantees.
fn skip_child_processing(
    parent: &SyntaxNode,
    child: &SyntaxNode,
    body_may_have_stubs: bool,
) -> bool {
    let kind = child.kind();
    kind == MACRO_ARGUMENT.raw()
        || kind == MACRO_BODY.raw()
        || RS_DOC_COMMENTS.contains(kind)
        || kind == BLOCK.raw() && parent.kind() == FUNCTION.raw() && !body_may_have_stubs
}

fn block_child(node: &SyntaxNode) -> Option<SyntaxNode> {
    node.children().find(|child| child.kind() == BLOCK.raw())
}

/// `shouldCreateStub` of the element type of `node`. `parent_is_stub` tells whether a stub was
/// created for the parent, or the parent is the file.
fn should_create_stub(rule: StubCreationRule, node: &SyntaxNode, parent_is_stub: bool) -> bool {
    match rule {
        StubCreationRule::Always => true,
        StubCreationRule::IfParentIsStub => parent_is_stub,
        StubCreationRule::MacroCall => {
            let Some(parent) = node.parent() else {
                return false;
            };
            let parent_kind = parent.kind();
            is_file_or_mod(&parent)
                || parent_kind == MEMBERS.raw()
                || [MACRO_EXPR, MACRO_TYPE, BLOCK]
                    .iter()
                    .any(|kind| kind.raw() == parent_kind)
                    && parent_is_stub
        }
        StubCreationRule::InnerAttr => {
            node.parent()
                .is_some_and(|parent| is_function_body(&parent))
                || parent_is_stub
        }
        StubCreationRule::Block => {
            if node
                .parent()
                .is_some_and(|parent| parent.kind() == FUNCTION.raw())
            {
                has_child_in(node, RS_ITEMS_AND_INNER_ATTR) || contains_items(node)
            } else {
                parent_is_stub || has_child_in(node, RS_ITEMS)
            }
        }
        StubCreationRule::Stmt => {
            should_create_expr_stub(node, parent_is_stub)
                || node
                    .children()
                    .any(|child| child.kind() == OUTER_ATTR.raw())
                    && contains_items(node)
        }
        StubCreationRule::Expr => should_create_expr_stub(node, parent_is_stub),
        StubCreationRule::Never => false,
    }
}

const RS_ITEMS_AND_INNER_ATTR: TokenSet = RS_ITEMS.union(token_set_of(&[MACRO, INNER_ATTR]));

fn is_file_or_mod(node: &SyntaxNode) -> bool {
    node.parent().is_none() || RS_MOD_OR_FILE.contains(node.kind())
}

fn is_function_body(node: &SyntaxNode) -> bool {
    node.kind() == BLOCK.raw()
        && node
            .parent()
            .is_some_and(|parent| parent.kind() == FUNCTION.raw())
}

fn has_child_in(node: &SyntaxNode, kinds: TokenSet) -> bool {
    node.children().any(|child| kinds.contains(child.kind()))
}

/// `ItemSeekingVisitor.containsItems`: whether the node or a descendant is an item or a
/// `macro_rules!`.
fn contains_items(node: &SyntaxNode) -> bool {
    node.descendants()
        .any(|it| RS_ITEMS.contains(it.kind()) || it.kind() == MACRO.raw())
}

/// Expressions get stubs only outside of function bodies, e.g. in constant initializers, array
/// sizes and const arguments of item signatures.
fn should_create_expr_stub(node: &SyntaxNode, parent_is_stub: bool) -> bool {
    let element = node.ancestors().find(|it| {
        it.parent()
            .is_some_and(|parent| RS_ITEMS.contains(parent.kind()) || parent.parent().is_none())
    });
    element.is_some_and(|element| !is_function_body(&element)) && parent_is_stub
}

/// A heuristic telling that a code block can't contain stubs, so that function bodies don't
/// have to be traversed or even parsed while building stubs (they are lazily parsed and stay
/// unparsed if not traversed). It can strictly say that a block does NOT have stubs, but can't
/// strictly say that a block has stubs.
pub struct BlockMayHaveStubsHeuristic;

/// `static`, `enum`, `impl`, `macro`, `mod`, `struct`, `union`, `trait`, `type`, `use`
const ITEM_DEF_KWS: TokenSet = token_set_of(&[
    STATIC, ENUM, IMPL, MACRO_KW, MOD, STRUCT, UNION, TRAIT, TYPE_KW, USE,
]);
const UNEXPECTED_NEXT_CONST_TOKENS: TokenSet = token_set_of(&[LBRACE, MOVE, OR]);

impl BlockMayHaveStubsHeuristic {
    /// Whether the block may contain items, inner attributes or macro definitions. Looks at the
    /// tokens of the block only, so an unparsed lazy block stays unparsed.
    pub fn block_may_have_stubs(block: &SyntaxNode) -> bool {
        debug_assert_eq!(
            block.kind(),
            BLOCK.raw(),
            "expected a block, found `{}`",
            block.text()
        );
        let tokens: Vec<(SyntaxKind, TextRange)> =
            match block.green().lazy().filter(|lazy| !lazy.is_parsed()) {
                Some(lazy) => {
                    let mut offset = TextSize::new(0);
                    lazy.lexemes()
                        .iter()
                        .filter_map(|&(kind, len)| {
                            let range = TextRange::at(offset, len);
                            offset += len;
                            Some((SyntaxKind::from_raw(kind)?, range))
                        })
                        .collect()
                }
                None => {
                    let mut offset = TextSize::new(0);
                    lex(&block.text())
                        .into_iter()
                        .map(|(kind, len)| {
                            let range = TextRange::at(offset, len);
                            offset += len;
                            (kind, range)
                        })
                        .collect()
                }
            };
        let text = match block.green().lazy() {
            Some(lazy) if !lazy.is_parsed() => lazy.text().to_owned(),
            _ => block.text(),
        };
        let tokens: Vec<(SyntaxKind, &str)> = tokens
            .into_iter()
            .filter(|(kind, _)| *kind != WHITE_SPACE && !RS_COMMENTS.contains(kind.raw()))
            .map(|(kind, range)| (kind, &text[std::ops::Range::<usize>::from(range)]))
            .collect();
        Self::tokens_may_have_stubs(&tokens)
    }

    fn tokens_may_have_stubs(tokens: &[(SyntaxKind, &str)]) -> bool {
        let mut prev_token: Option<SyntaxKind> = None;
        let mut prev_token_text: Option<&str> = None;
        for (index, &(token, text)) in tokens.iter().enumerate() {
            let next_token = tokens.get(index + 1).map(|&(kind, _)| kind);
            let looks_like_stub_element = ITEM_DEF_KWS.contains(token.raw())
                // `const` but not `*const`, `raw const`, const lambdas or `const {}`
                || token == CONST
                    && !(prev_token == Some(MUL) || prev_token == Some(IDENTIFIER) && prev_token_text == Some("raw"))
                    && !next_token.is_some_and(|next| UNEXPECTED_NEXT_CONST_TOKENS.contains(next.raw()))
                // `#!`
                || token == EXCL && prev_token == Some(SHA)
                // `macro_rules!`
                || token == EXCL && prev_token == Some(IDENTIFIER) && prev_token_text == Some("macro_rules")
                // `fn foo` (but not `fn()`)
                || token == IDENTIFIER && prev_token == Some(FN)
                || token == IDENTIFIER && text == "union" && next_token == Some(IDENTIFIER);
            if looks_like_stub_element {
                return true;
            }
            prev_token = Some(token);
            prev_token_text = (token == IDENTIFIER).then_some(text);
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use rover_base::ids::FileId;
    use rover_base::stdext::HashCode;
    use rover_syntax::literal::MacroBraces;
    use rover_syntax::parser::parse_file;

    use super::*;
    use crate::stubs::stub_implementations::{
        PathKind, RsStubLiteralKind, RsStubNode, RsVisStubKind, UnaryOperator,
    };
    use crate::stubs::stub_interfaces::{RsAttrProcMacroOwnerStub, RsAttributeOwnerStub};

    fn stub_class(payload: &RsStubPayload) -> &'static str {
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

    /// `DebugUtil.stubTreeToString`
    fn dump(tree: &StubTree) -> String {
        fn go(stub: RsStubNode<'_>, depth: usize, out: &mut String) {
            out.push_str(&"  ".repeat(depth));
            if depth == 0 {
                out.push_str(stub_class(stub.payload()));
            } else {
                out.push_str(stub.kind().debug_name());
                out.push(':');
                out.push_str(stub_class(stub.payload()));
            }
            out.push('\n');
            for child in stub.children() {
                go(child, depth + 1, out);
            }
        }
        let mut out = String::new();
        go(RsStubNode::root(tree).unwrap(), 0, &mut out);
        out
    }

    fn build(code: &str) -> (SyntaxNode, StubTree) {
        let root = parse_file(code, FileId(0)).syntax_node();
        let tree = RsStubBuilder::build(&root);
        (root, tree)
    }

    fn check(code: &str, expected: &str) {
        let (root, tree) = build(code);
        let expected: Vec<&str> = expected
            .lines()
            .filter(|line| !line.trim().is_empty())
            .collect();
        let indent = expected[0].len() - expected[0].trim_start().len();
        let expected: String = expected
            .iter()
            .map(|line| format!("{}\n", &line[indent..]))
            .collect();
        assert_eq!(dump(&tree), expected);
        // A fully parsed tree has the same stubs.
        root.descendants().for_each(drop);
        assert_eq!(dump(&RsStubBuilder::build(&root)), expected);
    }

    /// The outermost function bodies under `node`, in order, without parsing them.
    fn function_bodies(node: &SyntaxNode) -> Vec<SyntaxNode> {
        let mut bodies = Vec::new();
        for child in node.children() {
            if is_function_body(&child) {
                bodies.push(child);
            } else {
                bodies.extend(function_bodies(&child));
            }
        }
        bodies
    }

    fn payload(tree: &StubTree, kind: SyntaxKind, nth: usize) -> &RsStubPayload {
        RsStubNode::root(tree)
            .unwrap()
            .descendants()
            .filter(|stub| stub.kind() == kind)
            .nth(nth)
            .unwrap()
            .payload()
    }

    #[test]
    fn literal_is_not_stubbed_inside_statement() {
        check(
            "fn foo() { 0; }",
            "
            RsFileStub
              FUNCTION:RsFunctionStub
                VALUE_PARAMETER_LIST:RsPlaceholderStub
            ",
        );
        check(
            "fn foo() -> i32 { 2 + 2 }",
            "
            RsFileStub
              FUNCTION:RsFunctionStub
                VALUE_PARAMETER_LIST:RsPlaceholderStub
                RET_TYPE:RsPlaceholderStub
                  PATH_TYPE:RsPathTypeStub
                    PATH:RsPathStub
            ",
        );
    }

    #[test]
    fn lifetime_is_stubbed_inside_function_signature() {
        check(
            "fn foo<'a>(x: &'a str) -> i32 { 32 }",
            "
            RsFileStub
              FUNCTION:RsFunctionStub
                TYPE_PARAMETER_LIST:RsPlaceholderStub
                  LIFETIME_PARAMETER:RsLifetimeParameterStub
                VALUE_PARAMETER_LIST:RsPlaceholderStub
                  VALUE_PARAMETER:RsValueParameterStub
                    REF_LIKE_TYPE:RsRefLikeTypeStub
                      LIFETIME:RsLifetimeStub
                      PATH_TYPE:RsPathTypeStub
                        PATH:RsPathStub
                RET_TYPE:RsPlaceholderStub
                  PATH_TYPE:RsPathTypeStub
                    PATH:RsPathStub
            ",
        );
    }

    #[test]
    fn expressions_are_stubbed_inside_const_body() {
        check(
            "const C: i32 = 2 + 2;",
            "
            RsFileStub
              CONSTANT:RsConstantStub
                PATH_TYPE:RsPathTypeStub
                  PATH:RsPathStub
                BINARY_EXPR:RsPlaceholderStub
                  LIT_EXPR:RsLitExprStub
                  BINARY_OP:RsBinaryOpStub
                  LIT_EXPR:RsLitExprStub
            ",
        );
        check(
            "const C: i32 = {
                let a = 1;
                ;
                let b = a + 1;
                b
            };",
            "
            RsFileStub
              CONSTANT:RsConstantStub
                PATH_TYPE:RsPathTypeStub
                  PATH:RsPathStub
                BLOCK_EXPR:RsBlockExprStub
                  BLOCK:RsPlaceholderStub
                    LET_DECL:RsLetDeclStub
                      LIT_EXPR:RsLitExprStub
                    LET_DECL:RsLetDeclStub
                      BINARY_EXPR:RsPlaceholderStub
                        PATH_EXPR:RsPlaceholderStub
                          PATH:RsPathStub
                        BINARY_OP:RsBinaryOpStub
                        LIT_EXPR:RsLitExprStub
                    EXPR_STMT:RsExprStmtStub
                      PATH_EXPR:RsPlaceholderStub
                        PATH:RsPathStub
            ",
        );
        check(
            "type T = [u8; 2 + 2];",
            "
            RsFileStub
              TYPE_ALIAS:RsTypeAliasStub
                ARRAY_TYPE:RsArrayTypeStub
                  PATH_TYPE:RsPathTypeStub
                    PATH:RsPathStub
                  BINARY_EXPR:RsPlaceholderStub
                    LIT_EXPR:RsLitExprStub
                    BINARY_OP:RsBinaryOpStub
                    LIT_EXPR:RsLitExprStub
            ",
        );
    }

    #[test]
    fn function_block_is_stubbed_if_contains_items() {
        check(
            "fn foo() { union Foo {} }",
            "
            RsFileStub
              FUNCTION:RsFunctionStub
                VALUE_PARAMETER_LIST:RsPlaceholderStub
                BLOCK:RsPlaceholderStub
                  STRUCT_ITEM:RsStructItemStub
                    BLOCK_FIELDS:RsPlaceholderStub
            ",
        );
        check(
            "fn foo() { #![foo] }",
            "
            RsFileStub
              FUNCTION:RsFunctionStub
                VALUE_PARAMETER_LIST:RsPlaceholderStub
                BLOCK:RsPlaceholderStub
                  INNER_ATTR:RsInnerAttrStub
                    META_ITEM:RsMetaItemStub
                      PATH:RsPathStub
            ",
        );
        check(
            "fn foo() {
                let a = {
                    if true {
                        struct S;
                    } else {
                        foobar();
                    }
                };
            }",
            "
            RsFileStub
              FUNCTION:RsFunctionStub
                VALUE_PARAMETER_LIST:RsPlaceholderStub
                BLOCK:RsPlaceholderStub
                  BLOCK:RsPlaceholderStub
                    STRUCT_ITEM:RsStructItemStub
            ",
        );
    }

    #[test]
    fn attributed_statements() {
        check(
            "fn foo() {
                #[cfg(unix)]
                let a = 1;
                #[cfg(unix)]
                { 4 }
            }",
            "
            RsFileStub
              FUNCTION:RsFunctionStub
                VALUE_PARAMETER_LIST:RsPlaceholderStub
            ",
        );
        check(
            "fn foo() {
                #[cfg(unix)]
                let a = {
                    if true {
                        struct S;
                    } else {
                        foobar();
                    }
                };
            }",
            "
            RsFileStub
              FUNCTION:RsFunctionStub
                VALUE_PARAMETER_LIST:RsPlaceholderStub
                BLOCK:RsPlaceholderStub
                  LET_DECL:RsLetDeclStub
                    OUTER_ATTR:RsPlaceholderStub
                      META_ITEM:RsMetaItemStub
                        PATH:RsPathStub
                        META_ITEM_ARGS:RsMetaItemArgsStub
                          META_ITEM:RsMetaItemStub
                            PATH:RsPathStub
                    BLOCK:RsPlaceholderStub
                      STRUCT_ITEM:RsStructItemStub
            ",
        );
    }

    #[test]
    fn macro_calls() {
        check(
            "fn foo() { bar!(); }",
            "
            RsFileStub
              FUNCTION:RsFunctionStub
                VALUE_PARAMETER_LIST:RsPlaceholderStub
            ",
        );
        check(
            "fn foo() { bar!(); struct S; }",
            "
            RsFileStub
              FUNCTION:RsFunctionStub
                VALUE_PARAMETER_LIST:RsPlaceholderStub
                BLOCK:RsPlaceholderStub
                  MACRO_CALL:RsMacroCallStub
                    PATH:RsPathStub
                  STRUCT_ITEM:RsStructItemStub
            ",
        );
        check(
            "fn foo() { mod bar { include!(\"a.rs\"); } }",
            "
            RsFileStub
              FUNCTION:RsFunctionStub
                VALUE_PARAMETER_LIST:RsPlaceholderStub
                BLOCK:RsPlaceholderStub
                  MOD_ITEM:RsModItemStub
                    MACRO_CALL:RsMacroCallStub
                      PATH:RsPathStub
                      INCLUDE_MACRO_ARGUMENT:RsPlaceholderStub
                        LIT_EXPR:RsLitExprStub
            ",
        );
        check(
            "fn foo() { { macro_rules! foo {} }; }",
            "
            RsFileStub
              FUNCTION:RsFunctionStub
                VALUE_PARAMETER_LIST:RsPlaceholderStub
                BLOCK:RsPlaceholderStub
                  MACRO:RsMacroStub
            ",
        );
    }

    #[test]
    fn incomplete_paths() {
        check(
            "use foo::;\nuse foo::::bar;",
            "
            RsFileStub
              USE_ITEM:RsUseItemStub
                USE_SPECK:RsUseSpeckStub
                  PATH:RsPathStub
                    PATH:RsPathStub
              USE_ITEM:RsUseItemStub
                USE_SPECK:RsUseSpeckStub
                  PATH:RsPathStub
                    PATH:RsPathStub
                      PATH:RsPathStub
            ",
        );
    }

    #[test]
    fn unsafe_extern_block_payloads() {
        let (_, tree) = build(
            r#"
            unsafe extern "C" {
                safe fn f();
                safe static S: i32;
                unsafe fn g();
                fn h();
                static T: i32;
            }
            extern "C" { fn i(); }
            "#,
        );
        let foreign_mod = |nth| match payload(&tree, FOREIGN_MOD_ITEM, nth) {
            RsStubPayload::ForeignMod(foreign_mod) => foreign_mod.clone(),
            _ => panic!(),
        };
        assert!(foreign_mod(0).is_unsafe());
        assert!(!foreign_mod(1).is_unsafe());
        let function = |nth| match payload(&tree, FUNCTION, nth) {
            RsStubPayload::Function(function) => (function.is_safe(), function.is_unsafe()),
            _ => panic!(),
        };
        assert_eq!(function(0), (true, false));
        assert_eq!(function(1), (false, true));
        assert_eq!(function(2), (false, false));
        assert_eq!(function(3), (false, false));
        let constant = |nth| match payload(&tree, CONSTANT, nth) {
            RsStubPayload::Constant(constant) => constant.is_safe(),
            _ => panic!(),
        };
        assert!(constant(0));
        assert!(!constant(1));
    }

    #[test]
    fn stub_payloads() {
        let (_, tree) = build(
            r#"
            #![no_std]
            /// Calls `foo![]` and `foo! [x]`, never `foo!(x)`.
            #[macro_export(local_inner_macros)]
            macro_rules! foo { () => {} }
            #[derive(Clone, Serialize)]
            pub(crate) union U { x: i32 }
            #[cfg_attr(unix, rustfmt::skip)]
            unsafe auto trait Tr {}
            impl !Send for U {}
            #[proc_macro]
            pub const unsafe extern "C" fn f(&mut self, (a, b): (u8, u8), ...) {}
            static mut M: [u8; 0x10u8] = [-1; 2];
            pub macro m2($x:expr) { $x }
            m2!(a b);
            extern crate self as me;
            type F = unsafe extern "C" fn() -> *const u8;
            fn g<T: ?Sized + ~const Tr>() {}
        "#,
        );
        let RsStubPayload::File(file) = payload(&tree, FILE, 0) else {
            panic!()
        };
        assert!(file.may_have_stdlib_attributes());
        assert!(file.has_attrs());
        assert!(!file.may_have_recursion_limit_attribute());

        let RsStubPayload::Macro(mac) = payload(&tree, MACRO, 0) else {
            panic!()
        };
        assert_eq!(mac.name.as_deref(), Some("foo"));
        assert_eq!(mac.macro_body.as_deref(), Some("{ () => {} }"));
        assert_eq!(mac.body_hash, Some(HashCode::compute("{ () => {} }")));
        assert_eq!(mac.preferred_braces, MacroBraces::Bracks);
        assert!(mac.may_have_macro_export());
        assert!(mac.may_have_macro_export_local_inner_macros());
        assert!(!mac.may_have_custom_attrs());

        let RsStubPayload::StructItem(union) = payload(&tree, STRUCT_ITEM, 0) else {
            panic!()
        };
        assert_eq!(union.name.as_deref(), Some("U"));
        assert!(union.is_union());
        assert!(union.may_have_custom_derive());
        assert!(
            union
                .stubbed_text()
                .unwrap()
                .starts_with("#[derive(Clone, Serialize)]")
        );
        assert_eq!(union.end_of_attrs_offset(), TextSize::new(40));
        assert!(union.stubbed_text_hash().is_some());
        let RsStubPayload::Vis(vis) = payload(&tree, VIS, 0) else {
            panic!()
        };
        assert_eq!(vis.kind, RsVisStubKind::Restricted);

        let RsStubPayload::TraitItem(trait_) = payload(&tree, TRAIT_ITEM, 0) else {
            panic!()
        };
        assert!(trait_.is_unsafe() && trait_.is_auto());
        assert!(trait_.has_cfg_attr() && !trait_.may_have_custom_attrs());
        let RsStubPayload::ImplItem(impl_) = payload(&tree, IMPL_ITEM, 0) else {
            panic!()
        };
        assert!(impl_.is_negative_impl());

        let RsStubPayload::Function(function) = payload(&tree, FUNCTION, 0) else {
            panic!()
        };
        assert_eq!(function.name.as_deref(), Some("f"));
        assert_eq!(function.abi_name.as_deref(), Some("C"));
        assert!(function.is_const() && function.is_unsafe() && function.is_extern());
        assert!(function.is_variadic() && function.has_self_parameters());
        assert!(
            function.may_be_proc_macro_def() && !function.is_abstract() && !function.is_async()
        );
        assert_eq!(function.preferred_braces(), MacroBraces::Parens);
        let RsStubPayload::SelfParameter(self_parameter) = payload(&tree, SELF_PARAMETER, 0) else {
            panic!()
        };
        assert!(
            self_parameter.is_ref()
                && self_parameter.is_mut()
                && !self_parameter.is_explicit_type()
        );
        let RsStubPayload::ValueParameter(parameter) = payload(&tree, VALUE_PARAMETER, 0) else {
            panic!()
        };
        assert_eq!(parameter.pat_text.as_deref(), Some("(a, b)"));

        let RsStubPayload::Constant(constant) = payload(&tree, CONSTANT, 0) else {
            panic!()
        };
        assert!(constant.is_mut() && !constant.is_const());
        let RsStubPayload::LitExpr(size) = payload(&tree, LIT_EXPR, 0) else {
            panic!()
        };
        assert_eq!(
            size.kind,
            Some(RsStubLiteralKind::Integer {
                value: Some(16),
                ty: Some("u8")
            })
        );
        let RsStubPayload::UnaryExpr(minus) = payload(&tree, UNARY_EXPR, 0) else {
            panic!()
        };
        assert_eq!(minus.operator_type, UnaryOperator::Minus);

        let RsStubPayload::Macro2(macro2) = payload(&tree, MACRO_2, 0) else {
            panic!()
        };
        assert_eq!(&*macro2.macro_body, "{($x:expr) => {$x}}");
        let RsStubPayload::MacroCall(call) = payload(&tree, MACRO_CALL, 0) else {
            panic!()
        };
        assert_eq!(call.macro_body.as_deref(), Some("a b"));
        assert_eq!(call.body_hash, Some(HashCode::compute("a b")));
        let call_stub = RsStubNode::root(&tree)
            .unwrap()
            .descendants()
            .find(|stub| stub.kind() == MACRO_CALL)
            .unwrap();
        let body_range = call.body_text_range().unwrap();
        assert_eq!(
            body_range.start(),
            call_stub.text_range().start() + TextSize::new(4)
        );
        assert_eq!(body_range.len(), TextSize::new(3));

        let RsStubPayload::ExternCrateItem(extern_crate) = payload(&tree, EXTERN_CRATE_ITEM, 0)
        else {
            panic!()
        };
        assert_eq!(extern_crate.name.as_deref(), Some("self"));
        let RsStubPayload::Alias(alias) = payload(&tree, ALIAS, 0) else {
            panic!()
        };
        assert_eq!(alias.name.as_deref(), Some("me"));

        let RsStubPayload::FnPointerType(pointer) = payload(&tree, FN_POINTER_TYPE, 0) else {
            panic!()
        };
        assert!(pointer.is_unsafe && pointer.is_extern);
        assert_eq!(pointer.abi_name.as_deref(), Some("C"));
        let RsStubPayload::RefLikeType(ptr) = payload(&tree, REF_LIKE_TYPE, 0) else {
            panic!()
        };
        assert!(ptr.is_pointer && !ptr.is_ref && !ptr.is_mut);

        let RsStubPayload::Polybound(sized) = payload(&tree, POLYBOUND, 0) else {
            panic!()
        };
        assert!(sized.has_q && !sized.has_const);
        let RsStubPayload::Polybound(tilde) = payload(&tree, POLYBOUND, 1) else {
            panic!()
        };
        assert!(!tilde.has_q && tilde.has_const);
    }

    #[test]
    fn paths_and_meta_items() {
        let (_, tree) = build("#[path = \"a.rs\"] mod m; use ::{a, r#b as _}; use super::c::*;");
        let root = RsStubNode::root(&tree).unwrap();
        let mod_decl = root.find_child_by_kind(MOD_DECL_ITEM).unwrap();
        let meta = mod_decl.raw_meta_items();
        assert_eq!(meta.len(), 1);
        assert_eq!(meta[0].meta_item_name(), Some("path"));
        assert_eq!(meta[0].meta_item_value(), Some("a.rs"));
        let RsStubPayload::MetaItem(meta_item) = meta[0].payload() else {
            panic!()
        };
        assert!(meta_item.has_eq);

        let specks: Vec<_> = root
            .children_of_kind(USE_ITEM)
            .map(|it| it.use_speck().unwrap())
            .collect();
        let RsStubPayload::UseSpeck(group_speck) = specks[0].payload() else {
            panic!()
        };
        assert!(group_speck.has_colon_colon && !group_speck.is_star_import);
        let inner: Vec<_> = specks[0]
            .use_group()
            .unwrap()
            .children_of_kind(USE_SPECK)
            .collect();
        let path = inner[1].path().unwrap().path_stub().unwrap();
        assert_eq!(path.reference_name.as_deref(), Some("b"));
        assert_eq!(path.kind, PathKind::Identifier);
        assert_eq!(inner[1].alias().unwrap().name(), Some("_"));

        let RsStubPayload::UseSpeck(star) = specks[1].payload() else {
            panic!()
        };
        assert!(star.is_star_import);
        let path = specks[1].path().unwrap();
        assert_eq!(
            path.path_stub().unwrap().reference_name.as_deref(),
            Some("c")
        );
        let base = path.base_path().path_stub().unwrap();
        assert_eq!(base.kind, PathKind::Super);
        assert_eq!(base.reference_name.as_deref(), Some("super"));
    }

    #[test]
    fn custom_attributes_flags() {
        let (_, tree) = build(
            "#[foo::bar] struct A;\n#[rustfmt::skip] struct B;\n#[derive(Debug)] #[inline] struct C;\n#[my_attr] struct D;",
        );
        let flags: Vec<(bool, bool)> = RsStubNode::root(&tree)
            .unwrap()
            .children_of_kind(STRUCT_ITEM)
            .map(|it| {
                let RsStubPayload::StructItem(stub) = it.payload() else {
                    panic!()
                };
                (stub.may_have_custom_attrs(), stub.proc_macro_info.is_some())
            })
            .collect();
        assert_eq!(
            flags,
            [(true, true), (false, false), (false, false), (true, true)]
        );
    }

    #[test]
    fn unsafe_attributes() {
        let (_, tree) = build(
            r#"
            #![unsafe(no_mangle)]
            #[unsafe(export_name = "foo")] struct A;
            #[cfg_attr(unix, unsafe(link_section = ".text"))] struct B;
            #[no_mangle] #[derive(unsafe)] struct C;
        "#,
        );
        let root = RsStubNode::root(&tree).unwrap();
        let meta_items: Vec<(Option<&str>, bool)> = root
            .descendants()
            .filter(|stub| stub.kind() == META_ITEM)
            .map(|stub| {
                let RsStubPayload::MetaItem(payload) = stub.payload() else {
                    panic!()
                };
                (stub.meta_item_name(), payload.is_unsafe)
            })
            .collect();
        assert_eq!(
            meta_items,
            [
                (Some("no_mangle"), true),
                (Some("export_name"), true),
                (Some("cfg_attr"), false),
                (Some("unix"), false),
                (Some("link_section"), true),
                (Some("no_mangle"), false),
                (Some("derive"), false),
                (None, false),
            ]
        );
        let custom_attrs: Vec<bool> = root
            .children_of_kind(STRUCT_ITEM)
            .map(|it| {
                let RsStubPayload::StructItem(stub) = it.payload() else {
                    panic!()
                };
                stub.may_have_custom_attrs()
            })
            .collect();
        assert_eq!(custom_attrs, [false, false, false]);
    }

    #[test]
    fn predefined_tool_attributes_are_not_custom() {
        let (_, tree) = build(
            r#"
            #[diagnostic::on_unimplemented(message = "no")] struct A;
            #[cfg_attr(unix, diagnostic::do_not_recommend)] struct B;
            #[miri::foo] #[rust_analyzer::bar] struct C;
            #[clippy::foo] #[unknown_tool::foo] struct D;
        "#,
        );
        let flags: Vec<bool> = RsStubNode::root(&tree)
            .unwrap()
            .children_of_kind(STRUCT_ITEM)
            .map(|it| {
                let RsStubPayload::StructItem(stub) = it.payload() else {
                    panic!()
                };
                stub.may_have_custom_attrs()
            })
            .collect();
        assert_eq!(flags, [false, false, false, true]);
    }

    #[test]
    fn heuristic_keeps_bodies_without_items_unparsed() {
        let code = "
            struct S<'a, T: ?Sized>(&'a T);
            fn main() {
                let a = 123;
                let b = &raw const a;
                let p: *const u8 = &a;
                let l1 = const |x: i32| x;
                let l2 = const move |x: i32| x;
                let c = const { 1 };
                let lambda: &dyn for<'b> Fn(&'b str) -> S<'b, str> = &|s| S(s);
                let f: fn() = foo;
                foo!(a b);
            }
            fn items() { fn inner() {} }
            fn statics() { static X: i32 = 1; }
            fn consts() { const X: i32 = 1; }
            fn rules() { macro_rules! m {} }
            fn unions() { union U { a: u8 } }
            fn attrs() { #![allow(dead_code)] }
            fn impls() { { impl S {} } }
        ";
        let (root, tree) = build(code);
        let bodies = function_bodies(&root);
        assert_eq!(bodies.len(), 8);
        let parsed: Vec<bool> = bodies
            .iter()
            .map(|body| !body.green().is_unparsed_lazy())
            .collect();
        assert_eq!(parsed, [false, true, true, true, true, true, true, true]);
        // The body of `inner` was not traversed.
        assert!(
            function_bodies(&bodies[1])
                .iter()
                .all(|body| body.green().is_unparsed_lazy())
        );
        let stubbed_blocks = RsStubNode::root(&tree)
            .unwrap()
            .descendants()
            .filter(|stub| stub.kind() == BLOCK)
            .count();
        assert_eq!(stubbed_blocks, 8);

        let may_have_stubs = |code: &str| {
            let root = parse_file(code, FileId(0)).syntax_node();
            BlockMayHaveStubsHeuristic::block_may_have_stubs(&function_bodies(&root)[0])
        };
        assert!(!may_have_stubs("fn f() { let x = 1; }"));
        assert!(!may_have_stubs("fn f() { let x: *const i32; }"));
        assert!(!may_have_stubs("fn f() { let x = &raw const y; }"));
        assert!(!may_have_stubs("fn f() { const { 1 }; }"));
        assert!(!may_have_stubs("fn f() { let f: fn(); }"));
        assert!(!may_have_stubs("fn f() { let union = 1; }"));
        assert!(may_have_stubs("fn f() { const X: () = (); }"));
        assert!(may_have_stubs("fn f() { fn g() {} }"));
        assert!(may_have_stubs("fn f() { union U {} }"));
        assert!(may_have_stubs("fn f() { #![attr] }"));
        assert!(may_have_stubs("fn f() { macro_rules! m {} }"));
        assert!(may_have_stubs("fn f() { use foo; }"));
        // A parsed block gives the same answer.
        root.descendants().for_each(drop);
        assert!(!BlockMayHaveStubsHeuristic::block_may_have_stubs(
            &function_bodies(&root)[0]
        ));
    }

    #[test]
    fn function_inner_attributes_need_a_parsed_body() {
        let (_, tree) = build("fn f() { #![cfg(test)] } fn g() { #![allow(x)] struct S; }");
        let functions: Vec<_> = RsStubNode::root(&tree)
            .unwrap()
            .children_of_kind(FUNCTION)
            .collect();
        for function in &functions {
            let RsStubPayload::Function(stub) = function.payload() else {
                panic!()
            };
            assert!(stub.has_attrs());
        }
        let RsStubPayload::Function(f) = functions[0].payload() else {
            panic!()
        };
        assert!(f.may_have_cfg());
        let names: Vec<_> = functions[1]
            .raw_meta_items()
            .iter()
            .map(|meta| meta.meta_item_name())
            .collect();
        assert_eq!(names, [Some("allow")]);
    }
}
