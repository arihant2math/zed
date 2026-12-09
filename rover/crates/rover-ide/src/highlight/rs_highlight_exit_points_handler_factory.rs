//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/highlight/RsHighlightExitPointsHandlerFactory.kt

use rover_base::text::TextRange;
use rover_core::dfa::ExitPoint;
use rover_core::macros::{RsExpandedElementPsiElementExt, RsExpandedElementSyntaxTokenExt};
use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::psi::ext::{AnyRsFunctionOrLambda, RsBlockExprExt};
use rover_core::psi::rs_file::RsFileBase;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsBlockExpr, RsFunction, RsLambdaExpr, RsTryExpr};
use rover_syntax::red::{SyntaxElement, SyntaxToken};

use crate::framework::Editor;
use crate::highlight::{HighlightUsagesHandler, HighlightUsagesHandlerFactory};

/// Highlights the exit points of a function, closure or async block when the caret is on
/// `return`, `?`, `break`, `fn` or the `->` of the return type.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsHighlightExitPointsHandlerFactory;

impl HighlightUsagesHandlerFactory for RsHighlightExitPointsHandlerFactory {
    fn create_highlight_usages_handler(
        &self,
        _db: &RoverDb,
        _editor: &Editor,
        file: &RsFileBase,
        target: &SyntaxToken,
    ) -> Option<Box<dyn HighlightUsagesHandler>> {
        if !matches!(file, RsFileBase::File(_)) {
            return None;
        }
        let create_handler = |element: &SyntaxToken| {
            should_highlight_exit_points(element).then(|| {
                Box::new(RsHighlightExitPointsHandler {
                    target: element.clone(),
                }) as Box<dyn HighlightUsagesHandler>
            })
        };
        let prev_token = target.prev_token()?;
        create_handler(target).or_else(|| create_handler(&prev_token))
    }
}

fn should_highlight_exit_points(element: &SyntaxToken) -> bool {
    let kind = element.kind();
    let parent_kind = element.parent().map(|parent| parent.kind());
    kind == SyntaxKind::RETURN.raw()
        || kind == SyntaxKind::Q.raw() && parent_kind == Some(SyntaxKind::TRY_EXPR.raw())
        || kind == SyntaxKind::BREAK.raw()
        || kind == SyntaxKind::FN.raw() && parent_kind == Some(SyntaxKind::FUNCTION.raw())
        || kind == SyntaxKind::ARROW.raw()
            && parent_kind == Some(SyntaxKind::RET_TYPE.raw())
            && element
                .parent()
                .and_then(|ret_type| ret_type.parent())
                .is_some_and(|owner| {
                    owner.kind() == SyntaxKind::FUNCTION.raw()
                        || owner.kind() == SyntaxKind::LAMBDA_EXPR.raw()
                })
}

struct RsHighlightExitPointsHandler {
    target: SyntaxToken,
}

impl HighlightUsagesHandler for RsHighlightExitPointsHandler {
    fn targets(&self) -> Vec<SyntaxElement> {
        vec![SyntaxElement::Token(self.target.clone())]
    }

    fn select_targets(&self, targets: Vec<SyntaxElement>) -> Vec<SyntaxElement> {
        targets
    }

    fn compute_usages(&self, db: &RoverDb, _targets: &[SyntaxElement]) -> Vec<TextRange> {
        let mut usages: Vec<SyntaxElement> = Vec::new();
        let mut sink = |exit_point: ExitPoint| {
            let element = match exit_point {
                ExitPoint::Return { e } => Some(SyntaxElement::Node(e.syntax(db))),
                ExitPoint::TryExpr { e } => match e.cast::<RsTryExpr>() {
                    Some(try_expr) => try_expr
                        .try_syntax_node(db)
                        .and_then(|it| it.q())
                        .map(SyntaxElement::Token),
                    None => Some(SyntaxElement::Node(e.syntax(db))),
                },
                ExitPoint::DivergingExpr { e } | ExitPoint::TailExpr { e } => {
                    Some(SyntaxElement::Node(e.syntax(db)))
                }
                ExitPoint::InvalidTailStatement { .. } => None,
            };
            if let Some(element) = element
                && !is_expanded_from_macro(db, &element)
            {
                usages.push(element);
            }
        };

        let target_is_q = self.target.kind() == SyntaxKind::Q.raw();
        for ancestor in self.target.parent_ancestors() {
            if let Some(block_expr) = RsBlockExpr::cast(ancestor.clone()) {
                let block_expr = PsiNode::new(block_expr);
                if block_expr.is_try(db) && target_is_q {
                    break;
                }
                if block_expr.is_async(db) {
                    if let Some(block) = block_expr.block(db) {
                        ExitPoint::process_rs_block(db, &block, &mut sink);
                    }
                    break;
                }
            } else if let Some(function) = RsFunction::cast(ancestor.clone()) {
                let function = AnyRsFunctionOrLambda::Function(PsiNode::new(function));
                ExitPoint::process_rs_function_or_lambda(db, &function, &mut sink);
                break;
            } else if let Some(lambda) = RsLambdaExpr::cast(ancestor) {
                let lambda = AnyRsFunctionOrLambda::LambdaExpr(PsiNode::new(lambda));
                ExitPoint::process_rs_function_or_lambda(db, &lambda, &mut sink);
                break;
            }
        }

        // highlight only if target inside exit point
        let target_kind = self.target.kind();
        let target_inside_exit_point = usages.iter().any(|usage| match usage {
            SyntaxElement::Token(token) => *token == self.target,
            SyntaxElement::Node(node) => self.target.parent_ancestors().any(|it| it == *node),
        });
        if target_inside_exit_point
            || target_kind == SyntaxKind::FN.raw()
            || target_kind == SyntaxKind::ARROW.raw()
        {
            usages.iter().map(SyntaxElement::text_range).collect()
        } else {
            Vec::new()
        }
    }
}

fn is_expanded_from_macro(db: &RoverDb, element: &SyntaxElement) -> bool {
    match element {
        SyntaxElement::Node(node) => {
            PsiNode::new(RsNode::from(node.clone())).is_expanded_from_macro(db)
        }
        SyntaxElement::Token(token) => {
            RsExpandedElementSyntaxTokenExt::is_expanded_from_macro(token, db)
        }
    }
}
