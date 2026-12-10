//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/decl/FragmentKind.kt

use std::fmt;

use rover_cargo::project::workspace::Edition;
use rover_syntax::builder::PsiBuilder;
use rover_syntax::generated::SyntaxKind::{
    CONST, FLOAT_LITERAL, INTEGER_LITERAL, MINUS, QUOTE_IDENTIFIER, TT, UNDERSCORE,
};
use rover_syntax::parser::generated_parser;
use rover_syntax::parser::rust_parser_util;
use rover_syntax::parser::util::UtilPsiBuilderExt;
use rover_syntax::token_type::RS_IDENTIFIER_TOKENS;

/// A fragment specifier of a `macro_rules!` meta variable, e.g. `expr` in `$e:expr`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FragmentKind {
    Ident,
    Path,
    Expr,
    /// `expr_2021`: `expr` as matched before edition 2024, i.e. without `const { .. }` and `_`.
    Expr2021,
    Ty,
    Pat,
    PatParam,
    Stmt,
    Block,
    Item,
    Meta,
    Tt,
    Vis,
    Literal,
    Lifetime,
}

impl FragmentKind {
    pub const ALL: [FragmentKind; 15] = [
        FragmentKind::Ident,
        FragmentKind::Path,
        FragmentKind::Expr,
        FragmentKind::Expr2021,
        FragmentKind::Ty,
        FragmentKind::Pat,
        FragmentKind::PatParam,
        FragmentKind::Stmt,
        FragmentKind::Block,
        FragmentKind::Item,
        FragmentKind::Meta,
        FragmentKind::Tt,
        FragmentKind::Vis,
        FragmentKind::Literal,
        FragmentKind::Lifetime,
    ];

    fn kind(self) -> &'static str {
        match self {
            FragmentKind::Ident => "ident",
            FragmentKind::Path => "path",
            FragmentKind::Expr => "expr",
            FragmentKind::Expr2021 => "expr_2021",
            FragmentKind::Ty => "ty",
            FragmentKind::Pat => "pat",
            FragmentKind::PatParam => "pat_param",
            FragmentKind::Stmt => "stmt",
            FragmentKind::Block => "block",
            FragmentKind::Item => "item",
            FragmentKind::Meta => "meta",
            FragmentKind::Tt => "tt",
            FragmentKind::Vis => "vis",
            FragmentKind::Literal => "literal",
            FragmentKind::Lifetime => "lifetime",
        }
    }

    /// Parses a fragment of this kind at the current position of `builder` with the semantics of
    /// the latest edition.
    pub fn parse(self, builder: &mut PsiBuilder) -> bool {
        self.parse_in_edition(builder, Edition::LATEST)
    }

    /// Parses a fragment of this kind at the current position of `builder` as a macro defined in
    /// `edition` does. Before edition 2024, `expr` means `expr_2021`.
    pub fn parse_in_edition(self, builder: &mut PsiBuilder, edition: Edition) -> bool {
        builder.clear_frame();
        match self {
            FragmentKind::Ident => parse_identifier(builder),
            FragmentKind::Path => generated_parser::type_path_generic_args_no_type_qual(builder, 0),
            FragmentKind::Expr if edition >= Edition::Edition2024 => {
                generated_parser::expr(builder, 0, -1)
            }
            FragmentKind::Expr | FragmentKind::Expr2021 => parse_expr_2021(builder),
            FragmentKind::Ty => generated_parser::type_reference(builder, 0),
            // TODO `generated_parser::pat(builder, 0)` on 2021 edition
            FragmentKind::Pat => rust_parser_util::parse_simple_pat(builder),
            FragmentKind::PatParam => rust_parser_util::parse_simple_pat(builder),
            FragmentKind::Stmt => parse_statement(builder),
            FragmentKind::Block => rust_parser_util::parse_code_block_lazy(builder, 0),
            FragmentKind::Item => generated_parser::item(builder, 0),
            FragmentKind::Meta => generated_parser::meta_item_without_tt(builder, 0),
            FragmentKind::Vis => parse_vis(builder),
            FragmentKind::Tt => parse_tt(builder),
            FragmentKind::Lifetime => builder.consume_token_fast(QUOTE_IDENTIFIER.raw()),
            FragmentKind::Literal => parse_literal(builder),
        }
    }

    /// The textual fragment specifiers, e.g. `expr`, in declaration order.
    pub fn kinds() -> impl Iterator<Item = &'static str> + Clone {
        FragmentKind::ALL.into_iter().map(FragmentKind::kind)
    }

    pub fn from_string(s: &str) -> Option<FragmentKind> {
        FragmentKind::ALL.into_iter().find(|kind| kind.kind() == s)
    }
}

impl fmt::Display for FragmentKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self, f)
    }
}

fn parse_identifier(b: &mut PsiBuilder) -> bool {
    match b.token_type() {
        Some(kind) if RS_IDENTIFIER_TOKENS.contains(kind) => {
            b.advance_lexer();
            true
        }
        _ => false,
    }
}

/// `expr_2021` doesn't match `const { .. }` blocks and `_` expressions.
fn parse_expr_2021(b: &mut PsiBuilder) -> bool {
    match b.token_type() {
        Some(kind) if kind == CONST.raw() || kind == UNDERSCORE.raw() => false,
        _ => generated_parser::expr(b, 0, -1),
    }
}

fn parse_statement(b: &mut PsiBuilder) -> bool {
    generated_parser::let_decl(b, 0) || generated_parser::expr(b, 0, -1)
}

fn parse_vis(b: &mut PsiBuilder) -> bool {
    generated_parser::vis(b, 0);
    // Vis can be empty
    true
}

fn parse_tt(b: &mut PsiBuilder) -> bool {
    rust_parser_util::unpaired_token(b, 0) || rust_parser_util::parse_token_tree_lazy(b, 0, TT)
}

fn parse_literal(b: &mut PsiBuilder) -> bool {
    b.rollback_if_false(|b| {
        let has_minus = b.consume_token_fast(MINUS.raw());
        if !has_minus
            || b.token_type() == Some(INTEGER_LITERAL.raw())
            || b.token_type() == Some(FLOAT_LITERAL.raw())
        {
            generated_parser::lit_expr_without_attrs(b, 0)
        } else {
            false
        }
    })
}

impl From<FragmentKind> for u8 {
    fn from(kind: FragmentKind) -> u8 {
        kind as u8
    }
}

impl TryFrom<u8> for FragmentKind {
    type Error = u8;

    fn try_from(ordinal: u8) -> Result<FragmentKind, u8> {
        FragmentKind::ALL
            .get(ordinal as usize)
            .copied()
            .ok_or(ordinal)
    }
}
