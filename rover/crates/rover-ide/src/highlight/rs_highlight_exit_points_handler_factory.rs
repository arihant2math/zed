//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/highlight/RsHighlightExitPointsHandlerFactory.kt

use rover_base::text::TextRange;
use rover_core::psi::rs_file::{RsFile, RsFileBase};
use rover_db::RoverDb;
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
        db: &RoverDb,
        editor: &Editor,
        file: &RsFileBase,
        target: &SyntaxToken,
    ) -> Option<Box<dyn HighlightUsagesHandler>> {
        todo!()
    }
}

struct RsHighlightExitPointsHandler {
    file: RsFile,
    target: SyntaxToken,
}

impl HighlightUsagesHandler for RsHighlightExitPointsHandler {
    fn targets(&self) -> Vec<SyntaxElement> {
        vec![SyntaxElement::Token(self.target.clone())]
    }

    fn select_targets(&self, targets: Vec<SyntaxElement>) -> Vec<SyntaxElement> {
        targets
    }

    fn compute_usages(&self, db: &RoverDb, targets: &[SyntaxElement]) -> Vec<TextRange> {
        todo!()
    }
}
