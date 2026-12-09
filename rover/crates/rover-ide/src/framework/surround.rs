//! "Surround With" extension points, IntelliJ's `Surrounder` and `SurroundDescriptor`.

use rover_base::text::{TextRange, TextSize};
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;
use rover_syntax::red::SyntaxElement;

use crate::framework::action::ActionContext;

/// A code transformation offered by "Surround With".
pub trait Surrounder: Send + Sync {
    fn get_template_description(&self) -> String;

    fn is_applicable(&self, db: &RoverDb, elements: &[SyntaxElement]) -> bool;

    /// Surrounds `elements` and returns the range the caret is placed at (or selected) afterwards.
    fn surround_elements(
        &self,
        ctx: &mut ActionContext<'_>,
        elements: &[SyntaxElement],
    ) -> Option<TextRange>;

    /// The name of the surrounder type, e.g. `RsWithIfSurrounder`, identifying it in tests.
    fn class_name(&self) -> &'static str {
        crate::framework::action::short_type_name(std::any::type_name::<Self>())
    }
}

/// Describes the elements a group of surrounders applies to.
pub trait SurroundDescriptor: Send + Sync {
    fn get_elements_to_surround(
        &self,
        db: &RoverDb,
        file: &RsFile,
        start_offset: TextSize,
        end_offset: TextSize,
    ) -> Vec<SyntaxElement>;

    fn get_surrounders(&self) -> &'static [&'static dyn Surrounder];

    fn is_exclusive(&self) -> bool;
}
