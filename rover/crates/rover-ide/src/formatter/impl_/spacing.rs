//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/formatter/impl/spacing.kt

use rover_core::psi::element::{AnyRsItemElement, AnyRsNamedElement};
use rover_core::psi::ext::PsiElementSyntaxElementExt;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind::{self, *};
use rover_syntax::generated::nodes::RsMacroCall;
use rover_syntax::green::RawSyntaxKind;
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use rover_syntax::token_set::TokenSet;
use rover_syntax::token_type::{RS_COMMENTS, RS_KEYWORDS, RS_TYPES, token_set_of as ts};

use super::utils::*;
use crate::formatter::RsFmtContext;
use crate::formatter::settings::RsCodeStyleSettings;
use crate::framework::formatting::{Block, CommonCodeStyleSettings, Spacing, SpacingBuilder};

pub fn create_spacing_builder(
    common_settings: &CommonCodeStyleSettings,
    rust_settings: &RsCodeStyleSettings,
) -> SpacingBuilder {
    let sb1 = SpacingBuilder::new(common_settings)
        // Rules defined earlier have higher priority.
        // Beware of comments between blocks!
        //== some special operators
        .after_inside(COMMA.raw(), ts(&[BLOCK_FIELDS, ENUM_BODY]))
        .parent_dependent_lf_spacing(1, 1, true, 1)
        .after_inside(COMMA.raw(), ts(&[BLOCK_FIELDS, STRUCT_LITERAL_BODY]))
        .parent_dependent_lf_spacing(1, 1, true, 1)
        .after(COMMA.raw())
        .spacing(1, 1, 0, true, 0)
        .before(COMMA.raw())
        .space_if(false)
        .after(COLON.raw())
        .space_if(true)
        .before(COLON.raw())
        .space_if(false)
        .after(SEMICOLON.raw())
        .space_if(true)
        .before(SEMICOLON.raw())
        .space_if(false)
        .after_inside(
            AND.raw(),
            ts(&[REF_LIKE_TYPE, SELF_PARAMETER, PAT_REF, VALUE_PARAMETER]),
        )
        .spaces(0)
        .before_inside(Q.raw(), TRY_EXPR.raw())
        .spaces(0)
        .after_inside(UNARY_OPS, UNARY_EXPR.raw())
        .spaces(0)
        // `use ::{bar}`
        .between(USE.raw(), COLONCOLON.raw())
        .spaces(1)
        //== attributes
        .around_inside(ts(&[SHA, EXCL, LBRACK, RBRACK]), ATTRS)
        .spaces(0)
        .around_inside(ts(&[LPAREN, RPAREN]), META_ITEM_ARGS.raw())
        .spaces(0)
        .around(META_ITEM_ARGS.raw())
        .spaces(0)
        //== empty parens
        .between(LPAREN.raw(), RPAREN.raw())
        .spacing(0, 0, 0, false, 0)
        .between(LBRACK.raw(), RBRACK.raw())
        .spacing(0, 0, 0, false, 0)
        .between(LBRACE.raw(), RBRACE.raw())
        .spacing(0, 0, 0, false, 0)
        .between_inside(OR.raw(), OR.raw(), LAMBDA_EXPR.raw())
        .spacing(0, 0, 0, false, 0)
        //== paren delimited lists
        .after_inside(LPAREN.raw(), PAREN_LISTS)
        .spacing(0, 0, 0, true, 0)
        .before_inside(RPAREN.raw(), PAREN_LISTS)
        .spacing(0, 0, 0, true, 0)
        .after_inside(LBRACK.raw(), BRACK_LISTS)
        .spacing(0, 0, 0, true, 0)
        .before_inside(RBRACK.raw(), BRACK_LISTS)
        .spacing(0, 0, 0, true, 0)
        .after_inside(LBRACE.raw(), BRACE_LISTS)
        .spacing(0, 0, 0, true, 0)
        .before_inside(RBRACE.raw(), BRACE_LISTS)
        .spacing(0, 0, 0, true, 0)
        .after_inside(LT.raw(), ANGLE_LISTS)
        .spacing(0, 0, 0, true, 0)
        .before_inside(GT.raw(), ANGLE_LISTS)
        .spacing(0, 0, 0, true, 0)
        .around_inside(OR.raw(), VALUE_PARAMETER_LIST.raw())
        .spacing(0, 0, 0, false, 0);

    let sb2 = sb1
        //== items
        .before(VIS_RESTRICTION.raw()) // pub(crate)
        .spaces(0)
        .after(VIS.raw())
        .spaces(1)
        .between(VALUE_PARAMETER_LIST.raw(), RET_TYPE.raw())
        .spacing(1, 1, 0, true, 0)
        .before(WHERE_CLAUSE.raw())
        .spacing(1, 1, 0, true, 0)
        .before_inside(LBRACE.raw(), FLAT_BRACE_BLOCKS)
        .spaces(1)
        .between(ts(&[IDENTIFIER, FN]), VALUE_PARAMETER_LIST.raw())
        .space_if(false)
        .between(IDENTIFIER.raw(), TUPLE_FIELDS.raw())
        .spaces(0)
        .between(IDENTIFIER.raw(), TYPE_PARAMETER_LIST.raw())
        .space_if(false)
        .between(IDENTIFIER.raw(), TYPE_ARGUMENT_LIST.raw())
        .space_if(false)
        .between(IDENTIFIER.raw(), VALUE_ARGUMENT_LIST.raw())
        .space_if(false)
        .between(TYPE_PARAMETER_LIST.raw(), VALUE_PARAMETER_LIST.raw())
        .space_if(false)
        .before(VALUE_ARGUMENT_LIST.raw())
        .space_if(false)
        .between(BINDING_MODE.raw(), IDENTIFIER.raw())
        .spaces(1)
        .between(IMPL.raw(), TYPE_PARAMETER_LIST.raw())
        .spaces(0)
        .after_inside(TYPE_PARAMETER_LIST.raw(), IMPL_ITEM.raw())
        .spaces(1)
        .between_inside(ts(&[TYPE_PARAMETER_LIST]), RS_TYPES, IMPL_ITEM.raw())
        .spaces(1)
        // Handling blocks is pretty complicated. Do not tamper with
        // them too much and let rustfmt do all the pesky work.
        // Some basic transformation from in-line block to multi-line block
        // is also performed; see doc of #blockMustBeMultiLine() for details.
        .after_inside(LBRACE.raw(), BLOCK_LIKE)
        .parent_dependent_lf_spacing(1, 1, true, 0)
        .before_inside(RBRACE.raw(), BLOCK_LIKE)
        .parent_dependent_lf_spacing(1, 1, true, 0)
        .after_inside(LBRACE.raw(), FLAT_BRACE_BLOCKS)
        .parent_dependent_lf_spacing(1, 1, true, 0)
        .before_inside(RBRACE.raw(), FLAT_BRACE_BLOCKS)
        .parent_dependent_lf_spacing(1, 1, true, 0)
        .within_pair_inside(LBRACE.raw(), RBRACE.raw(), PAT_STRUCT.raw())
        .spacing(1, 1, 0, true, 0)
        .between_inside(IDENTIFIER.raw(), ALIAS.raw(), EXTERN_CRATE_ITEM.raw())
        .spaces(1)
        .between_inside(IDENTIFIER.raw(), TUPLE_FIELDS.raw(), ENUM_VARIANT.raw())
        .spaces(0)
        .between_inside(
            IDENTIFIER.raw(),
            VARIANT_DISCRIMINANT.raw(),
            ENUM_VARIANT.raw(),
        )
        .spaces(1);

    let spaces_around_assoc_type_binding = i32::from(rust_settings.space_around_assoc_type_binding);

    let sb3 = sb2
        //== types
        .after_inside(LIFETIME.raw(), REF_LIKE_TYPE.raw())
        .space_if(true)
        .between_inside(MUL.raw(), ts(&[CONST, MUT]), REF_LIKE_TYPE.raw())
        .spaces(0)
        .before(TYPE_PARAM_BOUNDS.raw())
        .spaces(0)
        .before_inside(LPAREN.raw(), PATH.raw())
        .spaces(0)
        .after(TYPE_QUAL.raw())
        .spaces(0)
        .between_inside(FOR.raw(), LT.raw(), FOR_LIFETIMES.raw())
        .spacing(0, 0, 0, true, 0)
        .between_inside(USE.raw(), LT.raw(), PRECISE_CAPTURING.raw())
        .spaces(0)
        .around(FOR_LIFETIMES.raw())
        .spacing(1, 1, 0, true, 0)
        .around_inside(EQ.raw(), ASSOC_TYPE_BINDING.raw())
        .spaces(spaces_around_assoc_type_binding)
        //?Sized
        .between_inside(Q.raw(), BOUND.raw(), POLYBOUND.raw())
        .spaces(0)
        //== expressions
        .before_inside(LPAREN.raw(), PAT_TUPLE_STRUCT.raw())
        .spaces(0)
        .before_inside(LBRACK.raw(), INDEX_EXPR.raw())
        .spaces(0)
        .after_inside(VALUE_PARAMETER_LIST.raw(), LAMBDA_EXPR.raw())
        .spacing(1, 1, 0, true, 1)
        .between(MATCH_ARM.raw(), MATCH_ARM.raw())
        .spacing(
            1,
            1,
            if rust_settings.allow_one_line_match {
                0
            } else {
                1
            },
            true,
            1,
        )
        .between(BLOCK.raw(), ELSE_BRANCH.raw())
        .spacing(1, 1, 0, false, 0)
        .between_inside(ELSE.raw(), BLOCK.raw(), ELSE_BRANCH.raw())
        .spacing(1, 1, 0, false, 0)
        //== macros
        .before_inside(EXCL.raw(), MACRO_CALL.raw())
        .spaces(0)
        .before_inside(EXCL.raw(), MACRO.raw())
        .spaces(0)
        .after_inside(EXCL.raw(), MACRO.raw())
        .spaces(1)
        .between_inside(IDENTIFIER.raw(), MACRO_BODY.raw(), MACRO.raw())
        .spaces(1)
        //== rules with very large area of application
        .around(NO_SPACE_AROUND_OPS)
        .spaces(0)
        .around(BINARY_OP.raw())
        .spaces(1)
        .around(SPACE_AROUND_OPS)
        .spaces(1)
        .around(RS_KEYWORDS)
        .spaces(1);

    apply_for_each(sb3, BLOCK_LIKE, |builder, kind| {
        builder.before(kind).spaces(1)
    })
}

/// The spacing between the children of formatting blocks.
pub trait SpacingExt {
    fn compute_spacing(
        &self,
        child1: Option<&dyn Block>,
        child2: &dyn Block,
        ctx: &RsFmtContext,
    ) -> Option<Spacing>;
}

impl<B: Block> SpacingExt for B {
    fn compute_spacing(
        &self,
        child1: Option<&dyn Block>,
        child2: &dyn Block,
        ctx: &RsFmtContext,
    ) -> Option<Spacing> {
        if let Some(child1) = child1
            && let Some(spacing) =
                SpacingContext::create(child1, child2, ctx).and_then(|cx| cx.custom_spacing())
        {
            return Some(spacing);
        }
        ctx.spacing_builder.spacing_for_kinds(
            self.text_range(),
            self.node_kind()?,
            spacing_kind(child1?)?,
            spacing_kind(child2)?,
        )
    }
}

/// The kind of `block` the spacing rules match. The recovery of the parser wraps an unexpected
/// token into an error node, which still spaces like the token: IntelliJ's in-memory trees
/// of edited code have no such nodes.
fn spacing_kind(block: &dyn Block) -> Option<RawSyntaxKind> {
    if let Some(SyntaxElement::Node(node)) = block.ast_node()
        && node.kind() == ERROR.raw()
        && let Some(SyntaxElement::Token(token)) = node.first_child_or_token()
        && node
            .last_child_or_token()
            .is_some_and(|last| last.text_range() == token.text_range())
    {
        return Some(token.kind());
    }
    block.node_kind()
}

/// The syntax element of a block backed by one, IntelliJ's `(block as? ASTBlock)?.node`.
fn ast_node(block: &dyn Block) -> Option<SyntaxElement> {
    block.ast_node()
}

struct SpacingContext<'a> {
    node1: SyntaxElement,
    node2: SyntaxElement,
    element_type1: SyntaxKind,
    element_type2: SyntaxKind,
    parent_psi: Option<SyntaxNode>,
    nc_psi1: SyntaxElement,
    nc_psi2: SyntaxElement,
    ctx: &'a RsFmtContext,
}

impl<'a> SpacingContext<'a> {
    fn create(
        child1: &dyn Block,
        child2: &dyn Block,
        ctx: &'a RsFmtContext,
    ) -> Option<SpacingContext<'a>> {
        let node1 = ast_node(child1)?;
        let node2 = ast_node(child2)?;
        let element_type1 = SyntaxKind::from_raw(node1.kind())?;
        let element_type2 = SyntaxKind::from_raw(node2.kind())?;
        let parent_psi = node1.parent();
        let (nc_psi1, nc_psi2) = SpacingContext::omit_comment_blocks(&node1, &node2);
        Some(SpacingContext {
            node1,
            node2,
            element_type1,
            element_type2,
            parent_psi,
            nc_psi1,
            nc_psi2,
            ctx,
        })
    }

    /// Handles blocks of comments to get proper spacing between items and statements.
    fn omit_comment_blocks(
        node1: &SyntaxElement,
        node2: &SyntaxElement,
    ) -> (SyntaxElement, SyntaxElement) {
        let nc_psi1 =
            if RS_COMMENTS.contains(node1.kind()) && has_line_break_after_in_same_parent(node1) {
                node1.get_prev_non_comment_sibling()
            } else {
                None
            };
        let nc_psi2 =
            if RS_COMMENTS.contains(node2.kind()) && has_line_break_before_in_same_parent(node2) {
                node2.get_next_non_comment_sibling()
            } else {
                None
            };
        (
            nc_psi1.unwrap_or_else(|| node1.clone()),
            nc_psi2.unwrap_or_else(|| node2.clone()),
        )
    }

    /// The spacing which does not depend on the declarative rules of the spacing builder.
    fn custom_spacing(&self) -> Option<Spacing> {
        let common = &self.ctx.common_settings;
        let (psi1, psi2) = (&self.node1, &self.node2);
        let is_comment2 = RS_COMMENTS.contains(self.element_type2.raw());
        let is_outer_attr2 = self.element_type2 == OUTER_ATTR;

        if self.element_type2 == EOL_COMMENT {
            return Some(Spacing::create_keeping_first_column_spacing(
                1,
                i32::MAX,
                true,
                common.keep_blank_lines_in_code,
            ));
        }

        // struct S {\n a: u32...
        if self.element_type1 == LBRACE
            && psi2
                .parent()
                .is_some_and(|parent| parent.kind() == BLOCK_FIELDS.raw())
            && psi2
                .parent()
                .and_then(|parent| parent.parent())
                .is_some_and(|parent| parent.kind() == STRUCT_ITEM.raw())
            && self.element_type2 != RBRACE
        {
            return Some(Spacing::create_spacing(1, 1, 1, true, 0));
        }

        // #[attr]\n<comment>\n => #[attr] <comment>\n etc.
        if self.element_type1 == OUTER_ATTR && is_comment2 {
            return Some(Spacing::create_spacing(1, 1, 0, true, 0));
        }

        // Determine spacing between macro invocation and it's arguments
        if self
            .parent_psi
            .as_ref()
            .is_some_and(|parent| RsMacroCall::can_cast(parent.kind()))
            && self.element_type1 == EXCL
        {
            return Some(
                if starts_with_lbrace(psi2) || self.element_type2 == IDENTIFIER {
                    Spacing::create_spacing(1, 1, 0, false, 0)
                } else {
                    Spacing::create_spacing(0, 0, 0, false, 0)
                },
            );
        }

        // Ensure that each attribute is in separate line; comment aware
        let psi1_is_outer_attr = self.element_type1 == OUTER_ATTR;
        let psi1_is_comment = RS_COMMENTS.contains(self.element_type1.raw());
        if psi1_is_outer_attr
            && (is_outer_attr2
                || self
                    .parent_psi
                    .as_ref()
                    .is_some_and(|parent| AnyRsItemElement::can_cast(parent.kind())))
            || psi1_is_comment
                && (is_outer_attr2
                    || psi1
                        .get_prev_non_comment_sibling()
                        .is_some_and(|prev| prev.kind() == OUTER_ATTR.raw()))
        {
            return Some(line_break(1, true, 0));
        }

        // Format blank lines between statements (or return expression)
        if self.nc_psi1.is_stmt_or_macro() && self.nc_psi2.is_stmt_or_expr() {
            return Some(line_break(
                1,
                common.keep_line_breaks,
                common.keep_blank_lines_in_code,
            ));
        }

        // Format blank lines between impl & trait members
        if self
            .parent_psi
            .as_ref()
            .is_some_and(|parent| parent.kind() == MEMBERS.raw())
            && AnyRsNamedElement::can_cast(self.nc_psi1.kind())
            && AnyRsNamedElement::can_cast(self.nc_psi2.kind())
        {
            return Some(line_break(
                1,
                common.keep_line_breaks,
                common.keep_blank_lines_in_declarations,
            ));
        }

        // Format blank lines between top level items
        if self.nc_psi1.is_top_level_item() && self.nc_psi2.is_top_level_item() {
            let blank_lines = if self.needs_blank_line_between_items() {
                self.ctx.rust_settings.min_number_of_blanks_between_items
            } else {
                0
            };
            return Some(line_break(
                1 + blank_lines,
                common.keep_line_breaks,
                common.keep_blank_lines_in_declarations,
            ));
        }

        // Format blank lines between items (e.g. inside function)
        if AnyRsItemElement::can_cast(self.nc_psi1.kind())
            && (AnyRsItemElement::can_cast(self.nc_psi2.kind()) || self.nc_psi2.is_stmt_or_expr())
            && !self
                .node2
                .as_node()
                .and_then(|node| node.first_child_or_token())
                .is_some_and(|first| RS_COMMENTS.contains(first.kind()))
        {
            return Some(line_break(1, true, 1));
        }

        None
    }

    fn needs_blank_line_between_items(&self) -> bool {
        if RS_COMMENTS.contains(self.element_type1.raw())
            || RS_COMMENTS.contains(self.element_type2.raw())
        {
            return false;
        }

        // Allow to keep consecutive runs of `use`, `const` or other "one line" items without blank lines
        if self.element_type1 == self.element_type2
            && ONE_LINE_ITEMS.contains(self.element_type1.raw())
        {
            return false;
        }

        // #![deny(missing_docs)
        // extern crate regex;
        if self.element_type1 == INNER_ATTR && self.element_type2 == EXTERN_CRATE_ITEM {
            return false;
        }

        true
    }
}

fn apply_for_each(
    builder: SpacingBuilder,
    token_set: TokenSet,
    block: impl FnMut(SpacingBuilder, RawSyntaxKind) -> SpacingBuilder,
) -> SpacingBuilder {
    token_set.iter().fold(builder, block)
}

fn line_break(min_line_feeds: i32, keep_line_breaks: bool, keep_blank_lines: i32) -> Spacing {
    Spacing::create_spacing(
        0,
        i32::MAX,
        min_line_feeds,
        keep_line_breaks,
        keep_blank_lines,
    )
}

fn has_line_break_after_in_same_parent(node: &SyntaxElement) -> bool {
    node.next_sibling_or_token().is_some_and(|next| {
        let first_leaf = first_leaf(next);
        is_white_space_with_line_break(first_leaf.as_ref())
    })
}

fn has_line_break_before_in_same_parent(node: &SyntaxElement) -> bool {
    node.prev_sibling_or_token().is_some_and(|prev| {
        let last_leaf = last_leaf(prev);
        is_white_space_with_line_break(last_leaf.as_ref())
    })
}

fn first_leaf(element: SyntaxElement) -> Option<SyntaxElement> {
    match element {
        SyntaxElement::Node(node) => node.first_token().map(SyntaxElement::Token),
        token => Some(token),
    }
}

fn last_leaf(element: SyntaxElement) -> Option<SyntaxElement> {
    match element {
        SyntaxElement::Node(node) => node.last_token().map(SyntaxElement::Token),
        token => Some(token),
    }
}

fn is_white_space_with_line_break(element: Option<&SyntaxElement>) -> bool {
    element
        .is_some_and(|element| element.kind() == WHITE_SPACE.raw() && element.text().contains('\n'))
}

/// Whether the text of `element` starts with `{`, without building the text of the whole
/// element: the arguments of a macro call can span thousands of lines.
fn starts_with_lbrace(element: &SyntaxElement) -> bool {
    match element {
        SyntaxElement::Token(token) => token.text().starts_with('{'),
        SyntaxElement::Node(node) => node
            .descendants_with_tokens()
            .filter_map(SyntaxElement::into_token)
            .find(|token| !token.text().is_empty())
            .is_some_and(|token| token.text().starts_with('{')),
    }
}
