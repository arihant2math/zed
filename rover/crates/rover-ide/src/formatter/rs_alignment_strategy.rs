//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/formatter/RsAlignmentStrategy.kt

use rover_syntax::generated::SyntaxKind;
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use rover_syntax::token_set::TokenSet;
use rover_syntax::token_type::token_set_of;

use crate::framework::Alignment;

use super::rs_fmt_context::RsFmtContext;

pub trait RsAlignmentStrategy {
    /// Requests current strategy for alignment to use for given child.
    fn get_alignment(
        &self,
        child: &SyntaxElement,
        parent: Option<&SyntaxNode>,
        child_ctx: &RsFmtContext,
    ) -> Option<Alignment>;

    /// Apply this strategy only when child element is in `tt`.
    fn align_if_syntax_kinds(self, tt: &[SyntaxKind]) -> Box<dyn RsAlignmentStrategy>
    where
        Self: Sized + 'static,
    {
        self.align_if_token_set(token_set_of(tt))
    }

    /// Apply this strategy only when child element type matches `filter_set`.
    fn align_if_token_set(self, filter_set: TokenSet) -> Box<dyn RsAlignmentStrategy>
    where
        Self: Sized + 'static,
    {
        self.align_if_predicate(move |child, _, _| filter_set.contains(child.kind()))
    }

    /// Apply this strategy only when `predicate` passes.
    fn align_if_predicate<P>(self, predicate: P) -> Box<dyn RsAlignmentStrategy>
    where
        Self: Sized + 'static,
        P: Fn(&SyntaxElement, Option<&SyntaxNode>, &RsFmtContext) -> bool + 'static,
    {
        Box::new(PredicateStrategy {
            inner: self,
            predicate,
        })
    }

    /// Returns [`NullStrategy`] if `condition` is `false`. Useful for making strategies
    /// configurable.
    fn align_if_bool(self, condition: bool) -> Box<dyn RsAlignmentStrategy>
    where
        Self: Sized + 'static,
    {
        if condition {
            Box::new(self)
        } else {
            Box::new(NullStrategy)
        }
    }
}

impl RsAlignmentStrategy for Box<dyn RsAlignmentStrategy> {
    fn get_alignment(
        &self,
        child: &SyntaxElement,
        parent: Option<&SyntaxNode>,
        child_ctx: &RsFmtContext,
    ) -> Option<Alignment> {
        (**self).get_alignment(child, parent, child_ctx)
    }
}

/// Always returns `None`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NullStrategy;

impl RsAlignmentStrategy for NullStrategy {
    fn get_alignment(
        &self,
        _child: &SyntaxElement,
        _parent: Option<&SyntaxNode>,
        _child_ctx: &RsFmtContext,
    ) -> Option<Alignment> {
        None
    }
}

struct PredicateStrategy<S, P> {
    inner: S,
    predicate: P,
}

impl<S, P> RsAlignmentStrategy for PredicateStrategy<S, P>
where
    S: RsAlignmentStrategy,
    P: Fn(&SyntaxElement, Option<&SyntaxNode>, &RsFmtContext) -> bool,
{
    fn get_alignment(
        &self,
        child: &SyntaxElement,
        parent: Option<&SyntaxNode>,
        child_ctx: &RsFmtContext,
    ) -> Option<Alignment> {
        if (self.predicate)(child, parent, child_ctx) {
            self.inner.get_alignment(child, parent, child_ctx)
        } else {
            None
        }
    }
}

struct WrapStrategy {
    alignment: Alignment,
}

impl RsAlignmentStrategy for WrapStrategy {
    fn get_alignment(
        &self,
        _child: &SyntaxElement,
        _parent: Option<&SyntaxNode>,
        _child_ctx: &RsFmtContext,
    ) -> Option<Alignment> {
        Some(self.alignment.clone())
    }
}

struct SharedStrategy;

impl RsAlignmentStrategy for SharedStrategy {
    fn get_alignment(
        &self,
        _child: &SyntaxElement,
        _parent: Option<&SyntaxNode>,
        child_ctx: &RsFmtContext,
    ) -> Option<Alignment> {
        child_ctx.shared_alignment.clone()
    }
}

/// Always returns `alignment`; pass [`Alignment::create`] for a fresh one.
pub fn alignment_strategy_wrap(alignment: Alignment) -> Box<dyn RsAlignmentStrategy> {
    Box::new(WrapStrategy { alignment })
}

/// Always returns [`RsFmtContext::shared_alignment`].
pub fn alignment_strategy_shared() -> Box<dyn RsAlignmentStrategy> {
    Box::new(SharedStrategy)
}
