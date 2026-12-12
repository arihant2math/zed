//! The headless replacement of the IntelliJ platform APIs the IDE features are written against:
//! annotators and inspections, quick fixes and intentions, completion, the editor, presentation
//! results, refactorings with their UI hooks, and the formatting engine.

pub mod action;
pub mod annotator;
pub mod completion;
pub(crate) mod editing;
pub mod editor;
pub mod editor_ext;
pub mod formatting;
pub mod hints;
pub mod legacy_completion;
pub mod prefix_matcher;
pub mod refactoring;
pub mod suggested_refactoring;
pub mod surround;

pub use self::action::*;
pub use self::annotator::*;
pub use self::completion::*;
pub use self::editor::*;
pub use self::editor_ext::EditorExt;
pub use self::formatting::*;
pub use self::hints::*;
pub use self::legacy_completion::*;
pub use self::prefix_matcher::*;
pub use self::refactoring::*;
pub use self::surround::*;

#[cfg(test)]
mod tests;
