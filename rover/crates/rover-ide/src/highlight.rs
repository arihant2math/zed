pub mod rs_highlight_await_handler_factory;
pub use self::rs_highlight_await_handler_factory::*;
pub mod rs_highlight_exit_points_handler_factory;
pub use self::rs_highlight_exit_points_handler_factory::*;
pub mod rs_highlighter;
pub use self::rs_highlighter::*;
pub mod rs_rainbow_visitor;
pub use self::rs_rainbow_visitor::*;

use rover_base::text::TextRange;
use rover_core::psi::rs_file::RsFileBase;
use rover_db::RoverDb;
use rover_syntax::red::{SyntaxElement, SyntaxToken};

use crate::framework::Editor;

/// Computes the occurrences highlighted when the caret is on a target, IntelliJ's
/// `HighlightUsagesHandlerBase`.
pub trait HighlightUsagesHandler {
    fn targets(&self) -> Vec<SyntaxElement>;

    fn select_targets(&self, targets: Vec<SyntaxElement>) -> Vec<SyntaxElement>;

    /// The ranges of the occurrences of `targets` to highlight.
    fn compute_usages(&self, db: &RoverDb, targets: &[SyntaxElement]) -> Vec<TextRange>;
}

/// Creates a [`HighlightUsagesHandler`] for the leaf under the caret, IntelliJ's
/// `HighlightUsagesHandlerFactoryBase`.
pub trait HighlightUsagesHandlerFactory {
    fn create_highlight_usages_handler(
        &self,
        db: &RoverDb,
        editor: &Editor,
        file: &RsFileBase,
        target: &SyntaxToken,
    ) -> Option<Box<dyn HighlightUsagesHandler>>;
}
