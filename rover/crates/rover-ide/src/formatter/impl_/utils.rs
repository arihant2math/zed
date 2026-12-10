//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/formatter/impl/utils.kt

use std::fmt;
use std::iter;

use rover_core::psi::element::{AnyRsItemElement, AnyRsMod};
use rover_core::psi::ext::AnyRsAttr;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind::{self, *};
use rover_syntax::generated::nodes::{RsBlock, RsExpr, RsMacroCall, RsStmt};
use rover_syntax::red::SyntaxElement;
use rover_syntax::token_set::TokenSet;
use rover_syntax::token_type::{RS_OPERATORS, token_set_of as ts};

pub const SPECIAL_MACRO_ARGS: TokenSet = ts(&[
    FORMAT_MACRO_ARGUMENT,
    EXPR_MACRO_ARGUMENT,
    VEC_MACRO_ARGUMENT,
    ASSERT_MACRO_ARGUMENT,
    INCLUDE_MACRO_ARGUMENT,
]);

pub const NO_SPACE_AROUND_OPS: TokenSet = ts(&[COLONCOLON, DOT, DOTDOT, DOTDOTDOT, DOTDOTEQ]);
pub const SPACE_AROUND_OPS: TokenSet = RS_OPERATORS.difference(NO_SPACE_AROUND_OPS);
pub const UNARY_OPS: TokenSet = ts(&[MINUS, MUL, EXCL, AND, ANDAND]);

pub const PAREN_DELIMITED_BLOCKS: TokenSet = ts(&[
    VALUE_PARAMETER_LIST,
    PAREN_EXPR,
    TUPLE_EXPR,
    TUPLE_TYPE,
    VALUE_ARGUMENT_LIST,
    PAT_TUP,
    TUPLE_FIELDS,
    VIS_RESTRICTION,
])
.union(SPECIAL_MACRO_ARGS);
pub const PAREN_LISTS: TokenSet = PAREN_DELIMITED_BLOCKS.union(ts(&[PAT_TUPLE_STRUCT]));

pub const BRACK_DELIMITED_BLOCKS: TokenSet =
    ts(&[ARRAY_TYPE, ARRAY_EXPR]).union(SPECIAL_MACRO_ARGS);
pub const BRACK_LISTS: TokenSet = BRACK_DELIMITED_BLOCKS.union(ts(&[INDEX_EXPR]));

pub const BLOCK_LIKE: TokenSet = ts(&[
    BLOCK,
    BLOCK_FIELDS,
    STRUCT_LITERAL_BODY,
    MATCH_BODY,
    ENUM_BODY,
    MEMBERS,
]);
pub const BRACE_LISTS: TokenSet = ts(&[USE_GROUP]).union(SPECIAL_MACRO_ARGS);
pub const BRACE_DELIMITED_BLOCKS: TokenSet = BLOCK_LIKE.union(BRACE_LISTS);

pub const ANGLE_DELIMITED_BLOCKS: TokenSet =
    ts(&[TYPE_PARAMETER_LIST, TYPE_ARGUMENT_LIST, FOR_LIFETIMES]);
pub const ANGLE_LISTS: TokenSet = ANGLE_DELIMITED_BLOCKS.union(ts(&[TYPE_QUAL, PRECISE_CAPTURING]));

pub const ATTRS: TokenSet = ts(&[OUTER_ATTR, INNER_ATTR]);
pub const MOD_LIKE_ITEMS: TokenSet = ts(&[FOREIGN_MOD_ITEM, MOD_ITEM]);

pub const DELIMITED_BLOCKS: TokenSet = BRACE_DELIMITED_BLOCKS
    .union(BRACK_DELIMITED_BLOCKS)
    .union(PAREN_DELIMITED_BLOCKS)
    .union(ANGLE_DELIMITED_BLOCKS);
pub const FLAT_BRACE_BLOCKS: TokenSet = MOD_LIKE_ITEMS.union(ts(&[PAT_STRUCT]));

pub const FN_DECLS: TokenSet = ts(&[FUNCTION, FN_POINTER_TYPE, LAMBDA_EXPR]);

pub const ONE_LINE_ITEMS: TokenSet = ts(&[
    USE_ITEM,
    CONSTANT,
    MOD_DECL_ITEM,
    EXTERN_CRATE_ITEM,
    TYPE_ALIAS,
    INNER_ATTR,
]);

fn parent_kind_is(element: &SyntaxElement, kinds: TokenSet) -> bool {
    element
        .parent()
        .is_some_and(|parent| kinds.contains(parent.kind()))
}

fn is_macro_call_in_block(element: &SyntaxElement) -> bool {
    RsMacroCall::can_cast(element.kind())
        && element
            .parent()
            .is_some_and(|parent| RsBlock::can_cast(parent.kind()))
}

/// Classifications of elements as statements, expressions and items.
pub trait UtilsPsiElementExt {
    fn is_top_level_item(&self) -> bool;

    fn is_stmt_or_expr(&self) -> bool;

    fn is_stmt_or_macro(&self) -> bool;
}

impl UtilsPsiElementExt for SyntaxElement {
    fn is_top_level_item(&self) -> bool {
        (AnyRsItemElement::can_cast(self.kind()) || AnyRsAttr::can_cast(self.kind()))
            && parent_kind_is(self, AnyRsMod::KINDS)
    }

    fn is_stmt_or_expr(&self) -> bool {
        RsStmt::can_cast(self.kind())
            || RsExpr::can_cast(self.kind())
            || is_macro_call_in_block(self)
    }

    fn is_stmt_or_macro(&self) -> bool {
        RsStmt::can_cast(self.kind()) || is_macro_call_in_block(self)
    }
}

/// Classifications of tree nodes by the delimited blocks they form.
pub trait UtilsAstNodeExt {
    fn is_delimited_block(&self) -> bool;

    fn is_flat_brace_block(&self) -> bool;

    /// A flat block is a Rust PSI element which does not denote separate PSI element for its
    /// _block_ part (e.g. `{...}`), for example `MOD_ITEM`.
    fn is_flat_block(&self) -> bool;

    fn is_block_delim(&self, parent: Option<&SyntaxElement>) -> bool;

    fn is_whitespace_or_empty(&self) -> bool;

    fn tree_non_ws_prev(&self) -> Option<SyntaxElement>;

    fn tree_non_ws_next(&self) -> Option<SyntaxElement>;
}

impl UtilsAstNodeExt for SyntaxElement {
    fn is_delimited_block(&self) -> bool {
        DELIMITED_BLOCKS.contains(self.kind())
    }

    fn is_flat_brace_block(&self) -> bool {
        FLAT_BRACE_BLOCKS.contains(self.kind())
    }

    fn is_flat_block(&self) -> bool {
        self.is_flat_brace_block() || self.kind() == PAT_TUPLE_STRUCT.raw()
    }

    fn is_block_delim(&self, parent: Option<&SyntaxElement>) -> bool {
        let Some(parent) = parent else {
            return false;
        };
        let parent_kind = parent.kind();
        let kind = self.kind();
        if kind == LBRACE.raw() || kind == RBRACE.raw() {
            BRACE_DELIMITED_BLOCKS.contains(parent_kind) || parent.is_flat_brace_block()
        } else if kind == LBRACK.raw() || kind == RBRACK.raw() {
            BRACK_LISTS.contains(parent_kind)
        } else if kind == LPAREN.raw() || kind == RPAREN.raw() {
            PAREN_LISTS.contains(parent_kind) || parent_kind == PAT_TUPLE_STRUCT.raw()
        } else if kind == LT.raw() || kind == GT.raw() {
            ANGLE_LISTS.contains(parent_kind)
        } else if kind == OR.raw() {
            parent_kind == VALUE_PARAMETER_LIST.raw()
                && parent
                    .parent()
                    .is_some_and(|it| it.kind() == LAMBDA_EXPR.raw())
        } else {
            false
        }
    }

    fn is_whitespace_or_empty(&self) -> bool {
        self.text_range().is_empty() || self.kind() == WHITE_SPACE.raw()
    }

    fn tree_non_ws_prev(&self) -> Option<SyntaxElement> {
        iter::successors(
            self.prev_sibling_or_token(),
            SyntaxElement::prev_sibling_or_token,
        )
        .find(|it| it.kind() != WHITE_SPACE.raw())
    }

    fn tree_non_ws_next(&self) -> Option<SyntaxElement> {
        iter::successors(
            self.next_sibling_or_token(),
            SyntaxElement::next_sibling_or_token,
        )
        .find(|it| it.kind() != WHITE_SPACE.raw())
    }
}

/// A comma separated list of elements of kind `list` closed by `closing_brace`.
#[derive(Clone, Copy)]
pub struct CommaList {
    pub list: SyntaxKind,
    pub closing_brace: SyntaxKind,
    pub is_element: fn(&SyntaxElement) -> bool,
}

impl CommaList {
    const ALL: &'static [CommaList] = &[
        CommaList::new(BLOCK_FIELDS, RBRACE, |it| {
            it.kind() == NAMED_FIELD_DECL.raw()
        }),
        CommaList::new(STRUCT_LITERAL_BODY, RBRACE, |it| {
            it.kind() == STRUCT_LITERAL_FIELD.raw()
        }),
        CommaList::new(ENUM_BODY, RBRACE, |it| it.kind() == ENUM_VARIANT.raw()),
        CommaList::new(USE_GROUP, RBRACE, |it| it.kind() == USE_SPECK.raw()),
        CommaList::new(TUPLE_FIELDS, RPAREN, |it| {
            it.kind() == TUPLE_FIELD_DECL.raw()
        }),
        CommaList::new(VALUE_PARAMETER_LIST, RPAREN, |it| {
            it.kind() == VALUE_PARAMETER.raw()
        }),
        CommaList::new(VALUE_ARGUMENT_LIST, RPAREN, |it| {
            RsExpr::can_cast(it.kind())
        }),
        CommaList::new(VEC_MACRO_ARGUMENT, RBRACK, |it| RsExpr::can_cast(it.kind())),
    ];

    pub const fn new(
        list: SyntaxKind,
        closing_brace: SyntaxKind,
        is_element: fn(&SyntaxElement) -> bool,
    ) -> CommaList {
        CommaList {
            list,
            closing_brace,
            is_element,
        }
    }

    pub fn for_element(element_type: SyntaxKind) -> Option<&'static CommaList> {
        CommaList::ALL.iter().find(|it| it.list == element_type)
    }

    pub fn needs_space_before_closing_brace(&self) -> bool {
        self.closing_brace == RBRACE && self.list != USE_GROUP
    }

    pub fn is_element(&self, element: &SyntaxElement) -> bool {
        (self.is_element)(element)
    }
}

impl fmt::Debug for CommaList {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "CommaList({:?})", self.list)
    }
}
