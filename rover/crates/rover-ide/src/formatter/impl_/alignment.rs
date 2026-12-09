//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/formatter/impl/alignment.kt

use rover_syntax::generated::SyntaxKind::{self, *};
use rover_syntax::red::SyntaxElement;

use crate::formatter::blocks::RsFmtBlock;
use crate::formatter::impl_::{FN_DECLS, SPECIAL_MACRO_ARGS, UtilsAstNodeExt};
use crate::formatter::{
    NullStrategy, RsAlignmentStrategy, RsFmtContext, alignment_strategy_shared,
    alignment_strategy_wrap,
};
use crate::framework::Alignment;

fn align_multiline_parameters(_ctx: &RsFmtContext) -> bool {
    true
}

fn align_multiline_parameters_in_calls(_ctx: &RsFmtContext) -> bool {
    true
}

fn align_multiline_chained_methods(_ctx: &RsFmtContext) -> bool {
    false
}

fn wrap() -> Box<dyn RsAlignmentStrategy> {
    alignment_strategy_wrap(Alignment::create())
}

/// The alignment strategy a formatting block applies to its children.
pub trait AlignmentRsFmtBlockExt {
    fn get_alignment_strategy(&self) -> Box<dyn RsAlignmentStrategy>;
}

impl AlignmentRsFmtBlockExt for RsFmtBlock {
    fn get_alignment_strategy(&self) -> Box<dyn RsAlignmentStrategy> {
        let ctx = &self.ctx;
        let rust_settings = ctx.rust_settings;
        let kind = self.node().kind();
        let is = |it: SyntaxKind| kind == it.raw();

        if is(TUPLE_EXPR)
            || is(VALUE_ARGUMENT_LIST)
            || SPECIAL_MACRO_ARGS.contains(kind)
            || is(USE_GROUP)
        {
            wrap()
                .align_if_predicate(|child, parent, _| {
                    // Do not align if we have only one argument as this may lead to
                    // some quirks when that argument is tuple expr.
                    // Alignment do not allow "negative indentation" i.e.:
                    //     func((
                    //         happy tuple param
                    //     ))
                    // would be formatted to:
                    //     func((
                    //              happy tuple param
                    //          ))
                    // because due to applied alignment, closing paren has to be
                    // at least in the same column as the opening one.
                    let Some(parent) = parent else {
                        return true;
                    };
                    let (Some(l_brace), Some(r_brace)) =
                        (parent.first_child_or_token(), parent.last_child_or_token())
                    else {
                        return true;
                    };
                    let parent = SyntaxElement::from(parent.clone());
                    if l_brace.is_block_delim(Some(&parent))
                        && r_brace.is_block_delim(Some(&parent))
                    {
                        child.tree_non_ws_prev().as_ref() != Some(&l_brace)
                            || child.tree_non_ws_next().as_ref() != Some(&r_brace)
                    } else {
                        true
                    }
                })
                .align_unless_block_delim()
                .align_if_bool(align_multiline_parameters_in_calls(ctx))
        } else if is(TUPLE_TYPE) || is(TUPLE_FIELDS) {
            wrap()
                .align_unless_block_delim()
                .align_if_bool(align_multiline_parameters(ctx))
        } else if is(VALUE_PARAMETER_LIST) {
            alignment_strategy_shared()
                .align_unless_block_delim()
                .align_if_bool(align_multiline_parameters(ctx))
        } else if FN_DECLS.contains(kind) {
            alignment_strategy_shared().align_if_predicate(move |child, _, _| {
                let kind = child.kind();
                kind == RET_TYPE.raw() && rust_settings.align_ret_type
                    || kind == WHERE_CLAUSE.raw() && rust_settings.align_where_clause
            })
        } else if is(PAT_TUPLE_STRUCT) {
            wrap()
                .align_if_predicate(|child, parent, child_ctx| {
                    child_ctx.met_lbrace
                        && !child.is_block_delim(
                            parent.map(|it| SyntaxElement::from(it.clone())).as_ref(),
                        )
                })
                .align_if_bool(align_multiline_parameters_in_calls(ctx))
        } else if is(DOT_EXPR) {
            // DOT is synthetic's block representative
            alignment_strategy_shared()
                .align_if_syntax_kinds(&[DOT])
                .align_if_bool(align_multiline_chained_methods(ctx))
        } else if is(WHERE_CLAUSE) {
            wrap()
                .align_if_syntax_kinds(&[WHERE_PRED])
                .align_if_bool(rust_settings.align_where_bounds)
        } else if is(TYPE_PARAMETER_LIST) {
            wrap()
                .align_if_syntax_kinds(&[TYPE_PARAMETER, LIFETIME_PARAMETER])
                .align_if_bool(rust_settings.align_type_params)
        } else if is(FOR_LIFETIMES) {
            wrap()
                .align_if_syntax_kinds(&[LIFETIME_PARAMETER])
                .align_if_bool(rust_settings.align_type_params)
        } else {
            Box::new(NullStrategy)
        }
    }
}

pub trait AlignmentRsAlignmentStrategyExt {
    /// Restricts the strategy to children that are not delimiters of their block.
    fn align_unless_block_delim(self) -> Box<dyn RsAlignmentStrategy>;
}

impl AlignmentRsAlignmentStrategyExt for Box<dyn RsAlignmentStrategy> {
    fn align_unless_block_delim(self) -> Box<dyn RsAlignmentStrategy> {
        self.align_if_predicate(|child, parent, _| {
            !child.is_block_delim(parent.map(|it| SyntaxElement::from(it.clone())).as_ref())
        })
    }
}
