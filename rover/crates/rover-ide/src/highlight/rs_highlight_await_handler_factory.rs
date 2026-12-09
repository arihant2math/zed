//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/highlight/RsHighlightAwaitHandlerFactory.kt

use rover_base::text::TextRange;
use rover_core::psi::rs_file::{RsFile, RsFileBase};
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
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
        editor: &Editor,
        file: &RsFileBase,
        target: &SyntaxToken,
    ) -> Option<Box<dyn HighlightUsagesHandler>> {
        todo!()
    }
}

fn is_async(token: &SyntaxToken) -> bool {
    token.kind() == SyntaxKind::ASYNC.raw()
}

fn is_await(token: &SyntaxToken) -> bool {
    token.kind() == SyntaxKind::IDENTIFIER.raw() && token.text() == "await"
}

fn parent_async_function_or_block(db: &RoverDb, token: &SyntaxToken) -> Option<SyntaxNode> {
    todo!()
}

struct RsHighlightAsyncAwaitHandler {
    file: RsFile,
    parent_async_function_or_block: SyntaxNode,
}

impl HighlightUsagesHandler for RsHighlightAsyncAwaitHandler {
    fn targets(&self) -> Vec<SyntaxElement> {
        vec![SyntaxElement::Node(self.parent_async_function_or_block.clone())]
    }

    fn select_targets(&self, targets: Vec<SyntaxElement>) -> Vec<SyntaxElement> {
        targets
    }

    fn compute_usages(&self, db: &RoverDb, targets: &[SyntaxElement]) -> Vec<TextRange> {
        todo!()
    }
}
