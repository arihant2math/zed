//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/highlight/RsHighlightAwaitHandlerFactory.kt

use rover_base::text::TextRange;
use rover_core::psi::rs_file::RsFileBase;
use rover_core::psi::rs_recursive_visitor::RsRecursiveVisitor;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsDotExpr;
use rover_syntax::red::{SyntaxElement, SyntaxNode, SyntaxToken};

use crate::framework::Editor;
use crate::highlight::{HighlightUsagesHandler, HighlightUsagesHandlerFactory};

/// Highlights the `async` keyword of a function or block together with its `.await`s, and the
/// other way round.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsHighlightAwaitHandlerFactory;

impl HighlightUsagesHandlerFactory for RsHighlightAwaitHandlerFactory {
    fn create_highlight_usages_handler(
        &self,
        db: &RoverDb,
        _editor: &Editor,
        file: &RsFileBase,
        target: &SyntaxToken,
    ) -> Option<Box<dyn HighlightUsagesHandler>> {
        if !matches!(file, RsFileBase::File(_)) {
            return None;
        }
        let parent_async_function_or_block = if is_async(target) {
            target.parent()?
        } else if is_await(target) {
            parent_async_function_or_block(db, target)?
        } else {
            return None;
        };
        Some(Box::new(RsHighlightAsyncAwaitHandler {
            parent_async_function_or_block,
        }))
    }
}

fn is_async(token: &SyntaxToken) -> bool {
    token.kind() == SyntaxKind::ASYNC.raw()
}

fn is_await(token: &SyntaxToken) -> bool {
    token.kind() == SyntaxKind::IDENTIFIER.raw() && token.text() == "await"
}

fn parent_async_function_or_block(_db: &RoverDb, token: &SyntaxToken) -> Option<SyntaxNode> {
    token.parent_ancestors().find(|node| {
        let kind = node.kind();
        (kind == SyntaxKind::FUNCTION.raw() || kind == SyntaxKind::BLOCK_EXPR.raw())
            && node
                .children_with_tokens()
                .any(|child| child.as_token().is_some_and(is_async))
    })
}

struct AwaitCollector<'a> {
    db: &'a RoverDb,
    parent_async_function_or_block: &'a SyntaxNode,
    usages: Vec<TextRange>,
}

impl RsRecursiveVisitor for AwaitCollector<'_> {
    fn visit_element(&mut self, element: &SyntaxElement) {
        let Some(dot_expr) = element
            .as_node()
            .and_then(|node| RsDotExpr::cast(node.clone()))
        else {
            self.visit_children(element);
            return;
        };
        if let Some(identifier) = dot_expr
            .field_lookup()
            .and_then(|field_lookup| field_lookup.identifier())
            && is_await(&identifier)
            && parent_async_function_or_block(self.db, &identifier).as_ref()
                == Some(self.parent_async_function_or_block)
        {
            self.usages.push(identifier.text_range());
        }
        if let Some(expr) = dot_expr.expr() {
            self.visit_element(&SyntaxElement::Node(expr.syntax().clone()));
        }
    }
}

struct RsHighlightAsyncAwaitHandler {
    parent_async_function_or_block: SyntaxNode,
}

impl HighlightUsagesHandler for RsHighlightAsyncAwaitHandler {
    fn targets(&self) -> Vec<SyntaxElement> {
        vec![SyntaxElement::Node(
            self.parent_async_function_or_block.clone(),
        )]
    }

    fn select_targets(&self, targets: Vec<SyntaxElement>) -> Vec<SyntaxElement> {
        targets
    }

    fn compute_usages(&self, db: &RoverDb, _targets: &[SyntaxElement]) -> Vec<TextRange> {
        let mut collector = AwaitCollector {
            db,
            parent_async_function_or_block: &self.parent_async_function_or_block,
            usages: Vec::new(),
        };
        collector.visit_element(&SyntaxElement::Node(
            self.parent_async_function_or_block.clone(),
        ));
        collector.usages
    }
}
